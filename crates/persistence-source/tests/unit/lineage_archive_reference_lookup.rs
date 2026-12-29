use super::*;

#[test]
fn record_refs_handles_field_order_skips_non_file_and_checks_receipt() {
    use domain::evidence_lineage::{ReceiptKind, ReceiptRef};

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
    let seal = ArchiveSeal {
        manifest: "manifest".into(),
        storage_key: "scope".into(),
        root: "root".into(),
        index_digest: "digest".into(),
        receipt_id: receipt.id().into(),
        count: 1,
        source_id: source.source_id.clone(),
        revision: source.revision,
        kind: "native-processing".into(),
        prior_sequence: 0,
    };
    let payload = serde_json::json!({
        "version": {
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
    let mut found = Vec::new();
    record_refs::visit_file_references(&seal, &source, &bytes, &mut |id, gen, file_id| {
        found.push((id.to_owned(), gen.clone(), file_id.to_owned()));
        Ok(())
    })
    .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, generation);
    assert_eq!(found[0].2, "file-1");

    let mut wrong = seal;
    wrong.receipt_id = "other".into();
    assert!(matches!(
        record_refs::visit_file_references(&wrong, &source, &bytes, &mut |_, _, _| Ok(())),
        Err(Error::Conflict("archive execution receipt"))
    ));
}

#[test]
fn reference_locator_deduplicates_file_refs_and_rolls_back_generations_on_error() {
    use crate::lineage_archive::{open_store, ArchiveWriter, NativeRecord};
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
    let (receipt_b, rec3, _) = make_record("b", "third");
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
    let mut corrupt = Registration {
        intent: "corrupt".into(),
        sequence: 2,
        seal: writer.seal(&receipt_b, "native-processing").unwrap(),
    };
    corrupt.seal.index_digest = "0".repeat(64);

    let history = Rc::new(RefCell::new(ReferenceHistory::default()));
    let verified = Default::default();
    let store = open_store(dir.path(), false).unwrap();
    let cancel = AtomicBool::new(false);
    let (_, mut lookup) = prepare(
        &history,
        dir.path(),
        &store,
        &verified,
        &source,
        std::slice::from_ref(&first),
        &cancel,
    )
    .unwrap();
    let id = file_a.canonical_id().unwrap();
    assert_eq!(
        lookup(std::slice::from_ref(&id))
            .unwrap()
            .remove(&id)
            .map(|entry| entry.into_evidence_ref().unwrap()),
        Some(file_a.clone())
    );
    assert_eq!(
        history.borrow().locator.as_ref().unwrap().generations.len(),
        1
    );

    assert!(prepare(
        &history,
        dir.path(),
        &store,
        &verified,
        &source,
        &[first, corrupt],
        &cancel,
    )
    .is_err());
    assert_eq!(
        history.borrow().locator.as_ref().unwrap().generations.len(),
        1
    );
    assert_eq!(
        lookup(std::slice::from_ref(&id))
            .unwrap()
            .remove(&id)
            .map(|entry| entry.into_evidence_ref().unwrap()),
        Some(file_a)
    );
}
