use super::*;

#[test]
fn record_refs_handles_field_order_skips_non_file_and_checks_receipt() {
    use domain::evidence_lineage::{LineageRelationKind, ReceiptKind, ReceiptRef};

    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: 1,
    };
    let generation = GenerationRef::new(source.clone(), "a".repeat(64)).unwrap();
    let receipt = ReceiptRef::new(
        ReceiptKind::SnapshotAnalysis,
        generation.clone(),
        "receipt-1",
    )
    .unwrap();
    let payload = serde_json::json!({
        "relation": LineageRelationKind::Observation,
        "firstPublication": true,
        "version": {
            "identity": { "caseId": "case", "logicalKey": "k", "versionId": "v" },
            "contentSha256": "a".repeat(64),
            "definition": {
                "subject": {
                    "generation": &generation,
                    "artifactId": "art-1",
                    "kind": "artifact"
                },
                "fixedInputs": [
                    {
                        "fileEntryId": "file-1",
                        "generation": &generation,
                        "kind": "file"
                    }
                ]
            }
        },
        "execution": {
            "subject": {
                "kind": "assertion",
                "identity": { "caseId": "case", "logicalKey": "k", "versionId": "v" }
            },
            "verification": {
                "receipt": &receipt
            }
        }
    });
    let bytes = serde_json::to_vec(&payload).unwrap();
    let seal = ArchiveSeal {
        manifest: "m".into(),
        storage_key: "k".into(),
        root: "r".into(),
        index_digest: "d".into(),
        receipt_id: receipt.id().to_owned(),
        count: 1,
        source_id: source.source_id.clone(),
        revision: source.revision,
        kind: "native-processing".into(),
        prior_sequence: 0,
    };
    let file = EvidenceRef::file(generation, FileEntryId("file-1".into())).unwrap();
    let id = file.canonical_id_str();
    let found = extract_files_for_record(&seal, &source, &bytes, &[id]).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].1.matches(&file));
    assert!(extract_files_for_record(&seal, &source, &bytes, &["other"]).is_err());
    let mut other = source.clone();
    other.case_id = "another-case".into();
    assert!(extract_files_for_record(&seal, &other, &bytes, &[id]).is_err());
    let mut wrong_seal = seal.clone();
    wrong_seal.receipt_id = "other".into();
    assert!(matches!(
        extract_files_for_record(&wrong_seal, &source, &bytes, &[id]),
        Err(Error::Conflict("archive execution receipt"))
    ));
    let ns_payload = serde_json::json!({
        "version": { "definition": { "subject": &file } },
        "execution": { "verification": { "receipt": &receipt } }
    });
    let ns_bytes = serde_json::to_vec(&ns_payload).unwrap();
    let ns_seal = ArchiveSeal {
        kind: "namespace".into(),
        ..seal
    };
    assert!(extract_namespace_file(&ns_seal, &source, &ns_bytes, id)
        .unwrap()
        .matches(&file));
    assert!(extract_namespace_file(&ns_seal, &source, &ns_bytes, "other").is_err());
    assert!(extract_namespace_file(&ns_seal, &other, &ns_bytes, id).is_err());
    let mut wrong_ns = ns_seal;
    wrong_ns.receipt_id = "other".into();
    assert!(matches!(
        extract_namespace_file(&wrong_ns, &source, &ns_bytes, id),
        Err(Error::Conflict("archive execution receipt"))
    ));
}

#[test]
fn reference_locator_deduplicates_file_refs_and_rejects_unverified_suffixes() {
    use crate::lineage_archive::{reader::open, ArchiveWriter, NativeRecord};
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, LineageRelationKind, ReceiptKind, ReceiptRef, VerificationClaim,
            VerificationKind,
        },
        structure::StructureAttemptRef,
        ArtifactId,
    };

    let dir = tempfile::tempdir().unwrap();
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "dedup".into(),
        revision: 1,
    };
    let make_record = |gen_hex: &str, name: &str| {
        let generation = GenerationRef::new(source.clone(), gen_hex.repeat(64)).unwrap();
        let receipt =
            ReceiptRef::new(ReceiptKind::SnapshotAnalysis, generation.clone(), "receipt").unwrap();
        let file = EvidenceRef::file(generation.clone(), FileEntryId("shared".into())).unwrap();
        let version = AssertionSemanticVersion::new(AssertionDefinition {
            case_id: source.case_id.clone(),
            logical_key: name.into(),
            subject: EvidenceRef::artifact(generation, ArtifactId(name.into())).unwrap(),
            predicate: "observed".into(),
            scope: EvidenceScope::subject(),
            native_versions: vec![],
            fixed_inputs: vec![file.clone()],
            support_groups: vec![],
            confidence: Confidence::Candidate,
            assessment_rule: "test".into(),
            parser_id: "fixture".into(),
            parser_version: "1".into(),
            policy_version: "1".into(),
            payload: serde_json::json!({"name": name}),
        })
        .unwrap();
        let execution = ExecutionEvidenceLink::new(
            EvidenceRef::assertion(version.identity().clone()).unwrap(),
            "run",
            "work",
            StructureAttemptRef {
                attempt_id: "attempt".into(),
                owner: "owner".into(),
            },
            VerificationClaim::new(
                receipt.clone(),
                VerificationKind::MetadataAnalysis,
                EvidenceScope::subject(),
                None,
            )
            .unwrap(),
        )
        .unwrap();
        (
            receipt,
            NativeRecord {
                version,
                relation: LineageRelationKind::Observation,
                execution,
                page: "page".into(),
                position: 0,
                previous: None,
                first_publication: false,
            },
            file,
        )
    };
    let (receipt_a, rec1, file_a) = make_record("a", "first");
    let (_, rec2, _) = make_record("a", "second");
    let mut writer = ArchiveWriter::begin(
        dir.path(),
        &format!("{:064x}", 1),
        0,
        &receipt_a,
        "native-processing",
        2,
    )
    .unwrap();
    writer
        .append_with_assertion_history(rec1, |_, _| Ok(None))
        .unwrap();
    writer
        .append_with_assertion_history(rec2, |_, _| Ok(None))
        .unwrap();
    let first = Registration {
        intent: "first".into(),
        sequence: 1,
        seal: writer.seal(&receipt_a, "native-processing").unwrap(),
    };
    let (receipt_b, rec3, file_b) = make_record("b", "third");
    let mut writer = ArchiveWriter::begin(
        dir.path(),
        &format!("{:064x}", 2),
        1,
        &receipt_b,
        "native-processing",
        1,
    )
    .unwrap();
    writer
        .append_with_assertion_history(rec3, |_, _| Ok(None))
        .unwrap();
    let second = Registration {
        intent: "second".into(),
        sequence: 2,
        seal: writer.seal(&receipt_b, "native-processing").unwrap(),
    };
    let reader = open(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let history = reader
        .prepare_lookup(std::slice::from_ref(&first), &cancel)
        .unwrap();
    let (_, mut lookup) = history
        .prepare_reference_lookup(&source, std::slice::from_ref(&first), &cancel)
        .unwrap();
    let id = file_a.canonical_id().unwrap();
    let other_id = file_b.canonical_id().unwrap();
    let requested = [id.clone(), other_id.clone(), id.clone()];
    let found = lookup(&requested).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[&id].matches(&file_a));
    let mut corrupt = second.clone();
    corrupt.seal.index_digest = "0".repeat(64);
    assert!(reader
        .prepare_lookup(&[first.clone(), corrupt], &cancel)
        .is_err());
    assert_eq!(
        lookup(&requested).unwrap(),
        found,
        "only the verified prefix may supply references"
    );
    let registrations = [first, second];
    let extended = reader.prepare_lookup(&registrations, &cancel).unwrap();
    let (_, mut lookup) = extended
        .prepare_reference_lookup(&source, &registrations, &cancel)
        .unwrap();
    let found = lookup(&requested).unwrap();
    assert_eq!(found.len(), 2);
    assert!(found[&id].matches(&file_a));
    assert!(found[&other_id].matches(&file_b));
}
