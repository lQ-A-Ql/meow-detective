use std::sync::atomic::AtomicBool;

use domain::{
    evidence_lineage::{
        AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
        ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
        VerificationClaim, VerificationKind,
    },
    structure::{SourceRevisionRef, StructureAttemptRef},
    ArtifactId, FileEntryId,
};
use persistence_fjall::{KeyspaceName, PersistMode, WriteAction};
use persistence_sqlite::repositories::{
    LineageArchiveIndex as Index, LineageArchiveRecord as NativeRecord,
    LineageArchiveRegistration as Registration,
};

use super::super::fjall_lookup::{
    query_archive_index_with_mode, sorted_unique_by_encoded_id, HitPolicy, QueryMode,
};
use super::super::verification::demand_outputs::CompactOutputStore;
use super::super::{open, Error, Reader};
use crate::lineage_archive::{open_store, record_key, ArchiveWriter};

fn source(id: &str) -> SourceRevisionRef {
    SourceRevisionRef {
        case_id: "p0-case".into(),
        source_id: id.into(),
        revision: 1,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_processing_record(
    src: &SourceRevisionRef,
    gen_hex: &str,
    rcpt_id: &str,
    logical_key: &str,
    artifact_id: &str,
    file_id: &str,
    payload: serde_json::Value,
    relation: LineageRelationKind,
    pos: u32,
) -> (ReceiptRef, NativeRecord, EvidenceRef) {
    let generation = GenerationRef::new(src.clone(), gen_hex.repeat(64)).unwrap();
    let receipt =
        ReceiptRef::new(ReceiptKind::SnapshotAnalysis, generation.clone(), rcpt_id).unwrap();
    let file = EvidenceRef::file(generation.clone(), FileEntryId(file_id.into())).unwrap();
    let subject = EvidenceRef::artifact(generation, ArtifactId(artifact_id.into())).unwrap();
    let version = AssertionSemanticVersion::new(AssertionDefinition {
        case_id: src.case_id.clone(),
        logical_key: logical_key.into(),
        subject,
        predicate: "native-parser-record".into(),
        scope: EvidenceScope::subject(),
        native_versions: vec![],
        fixed_inputs: vec![file.clone()],
        support_groups: vec![],
        confidence: Confidence::Candidate,
        assessment_rule: "test".into(),
        parser_id: "fixture".into(),
        parser_version: "1".into(),
        policy_version: "1".into(),
        payload,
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
            relation,
            execution,
            page: "page".into(),
            position: pos,
            previous: None,
            first_publication: false,
        },
        file,
    )
}

fn make_namespace_record(
    src: &SourceRevisionRef,
    gen_hex: &str,
    rcpt_id: &str,
    file_id: &str,
    pos: u32,
) -> (ReceiptRef, NativeRecord, EvidenceRef) {
    let generation = GenerationRef::new(src.clone(), gen_hex.repeat(64)).unwrap();
    let receipt =
        ReceiptRef::new(ReceiptKind::SnapshotAnalysis, generation.clone(), rcpt_id).unwrap();
    let file = EvidenceRef::file(generation, FileEntryId(file_id.into())).unwrap();
    let version = AssertionSemanticVersion::new(AssertionDefinition {
        case_id: src.case_id.clone(),
        logical_key: file_id.into(),
        subject: file.clone(),
        predicate: "native-namespace-record".into(),
        scope: EvidenceScope::subject(),
        native_versions: vec![],
        fixed_inputs: vec![],
        support_groups: vec![],
        confidence: Confidence::Candidate,
        assessment_rule: "test".into(),
        parser_id: "fixture".into(),
        parser_version: "1".into(),
        policy_version: "1".into(),
        payload: serde_json::json!({ "file": file_id }),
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
            position: pos,
            previous: None,
            first_publication: false,
        },
        file,
    )
}

fn write_archive(
    dir: &std::path::Path,
    manifest_seed: u64,
    prior: u64,
    receipt: &ReceiptRef,
    kind: &str,
    records: Vec<NativeRecord>,
) -> persistence_sqlite::repositories::ArchiveSeal {
    let mut writer = ArchiveWriter::begin(
        dir,
        &format!("{manifest_seed:064x}"),
        prior,
        receipt,
        kind,
        records.len() as u64,
    )
    .unwrap();
    for rec in records {
        writer
            .append_with_assertion_history(rec, |_, _| Ok(None))
            .unwrap();
    }
    writer.seal(receipt, kind).unwrap()
}

#[test]
fn sparse_and_dense_index_queries_match_across_lengths_duplicates_and_large_fanout() {
    let dir = tempfile::tempdir().unwrap();
    let src = source("cmp");
    let keys = ["a", "z", "aa", "file:9", "file:10", "a", "aa", "z"];
    let mut records = Vec::new();
    let mut receipt = None;
    for (i, key) in keys.iter().enumerate() {
        let (r, rec, _) = make_processing_record(
            &src,
            "a",
            "rcpt",
            key,
            "hot-art",
            "f-1",
            serde_json::json!({ "i": i }),
            LineageRelationKind::ContentDependency,
            i as u32,
        );
        receipt = Some(r);
        records.push(rec);
    }
    // Add >256 ordinals sharing one logical key ("fanout") and one BySubject key ("hot-art").
    for i in 0..270u32 {
        let (_, rec, _) = make_processing_record(
            &src,
            "a",
            "rcpt",
            "fanout",
            "hot-art",
            "f-1",
            serde_json::json!({ "fanout": i }),
            LineageRelationKind::ContentDependency,
            100 + i,
        );
        records.push(rec);
    }
    let receipt = receipt.unwrap();
    let seal = write_archive(dir.path(), 1, 0, &receipt, "native-processing", records);
    let store = open_store(dir.path(), false).unwrap();
    let snap = store.database().read_snapshot();
    let cancel = AtomicBool::new(false);
    let wanted =
        sorted_unique_by_encoded_id(&["z", "a", "missing", "file:10", "aa", "file:9", "fanout"]);
    for policy in [
        HitPolicy::MinOrdinal,
        HitPolicy::MaxOrdinal,
        HitPolicy::AllOrdinals,
    ] {
        let mut sparse = Vec::new();
        let mut dense = Vec::new();
        query_archive_index_with_mode(
            &snap,
            &seal,
            Index::Head,
            &wanted,
            policy,
            QueryMode::Sparse,
            &cancel,
            |i, ord| {
                sparse.push((i, ord));
                Ok(())
            },
        )
        .unwrap();
        query_archive_index_with_mode(
            &snap,
            &seal,
            Index::Head,
            &wanted,
            policy,
            QueryMode::Dense,
            &cancel,
            |i, ord| {
                dense.push((i, ord));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(sparse, dense, "mismatch for policy {policy:?}");
        if policy == HitPolicy::AllOrdinals {
            let fanout_idx = wanted.iter().position(|&k| k == "fanout").unwrap();
            let fanout_hits = sparse.iter().filter(|&&(i, _)| i == fanout_idx).count();
            assert_eq!(fanout_hits, 270);
        }
    }
}

#[test]
fn head_and_version_split_and_lazy_missing_slot_retry() {
    let dir = tempfile::tempdir().unwrap();
    let src_a = source("src-a");
    let src_b = source("src-b");
    let (ra1, rec_a1, _) = make_processing_record(
        &src_a,
        "a",
        "ra1",
        "k",
        "art",
        "f1",
        serde_json::json!({"v": 1}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let v1 = rec_a1.version.identity().version_id().to_owned();
    let (ra2, rec_a2, _) = make_processing_record(
        &src_a,
        "a",
        "ra2",
        "k",
        "art",
        "f1",
        serde_json::json!({"v": 2}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let v2 = rec_a2.version.identity().version_id().to_owned();
    let (ra3, rec_a3, _) = make_processing_record(
        &src_a,
        "a",
        "ra3",
        "k",
        "art",
        "f1",
        serde_json::json!({"v": 1}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let (rb, rec_b, _) = make_processing_record(
        &src_b,
        "b",
        "rb",
        "kb",
        "artb",
        "fb",
        serde_json::json!({"v": 99}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let vb = rec_b.version.identity().version_id().to_owned();
    let reg1 = Registration {
        intent: "a1".into(),
        sequence: 1,
        seal: write_archive(dir.path(), 1, 0, &ra1, "native-processing", vec![rec_a1]),
    };
    let reg2 = Registration {
        intent: "a2".into(),
        sequence: 2,
        seal: write_archive(dir.path(), 2, 1, &ra2, "native-processing", vec![rec_a2]),
    };
    let reg3 = Registration {
        intent: "a3".into(),
        sequence: 3,
        seal: write_archive(dir.path(), 3, 2, &ra3, "native-processing", vec![rec_a3]),
    };
    let reg_b = Registration {
        intent: "b1".into(),
        sequence: 4,
        seal: write_archive(dir.path(), 4, 0, &rb, "native-processing", vec![rec_b]),
    };
    let reader = open(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    // A, B, A across archives: Head hits reg3, Version v1 hits earliest reg1.
    let history = reader
        .prepare_assertion_history(vec![reg1.clone(), reg2.clone(), reg3.clone()], &cancel)
        .unwrap();
    let head = history.lookup(Index::Head, "k").unwrap().unwrap();
    assert_eq!(head.identity.version_id(), v1);
    let ver1 = history.lookup(Index::Version, &v1).unwrap().unwrap();
    assert_eq!(ver1.identity.version_id(), v1);
    let ver2 = history.lookup(Index::Version, &v2).unwrap().unwrap();
    assert_eq!(ver2.identity.version_id(), v2);

    // Lazy missing-slot retry on strict scoped handle: reg_b is out of verified scope.
    let case_regs = vec![reg1, reg2, reg3, reg_b.clone()];
    let scoped = reader
        .prepare_scoped_lookup(&case_regs, &[], &cancel)
        .unwrap();
    assert!(matches!(
        scoped.lookup_version(&vb),
        Err(Error::ArchiveHistoryChanged)
    ));
    let missing = scoped.take_missing_slots();
    assert_eq!(missing.len(), 1);
    assert!(reader
        .advance_scoped_lookup(
            &missing,
            &cancel,
            std::time::Instant::now() + std::time::Duration::from_secs(5)
        )
        .unwrap());
    let retried = reader
        .prepare_scoped_lookup(&case_regs, &missing, &cancel)
        .unwrap();
    assert_eq!(retried.lookup_version(&vb).unwrap().unwrap().0, 4);
}

#[test]
fn processing_verification_skips_namespace_when_covered_and_resolves_namespace_only_parent() {
    let dir = tempfile::tempdir().unwrap();
    let src = source("ns-skip");
    let (r_ns, rec_ns, _) = make_namespace_record(&src, "a", "rns", "f1", 0);
    let ns_reg = Registration {
        intent: "ns".into(),
        sequence: 1,
        seal: write_archive(dir.path(), 1, 0, &r_ns, "namespace", vec![rec_ns]),
    };
    let (r_p1, rec_p1, _) = make_processing_record(
        &src,
        "a",
        "rp1",
        "k1",
        "a1",
        "f1",
        serde_json::json!({"n": 1}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let p1_reg = Registration {
        intent: "p1".into(),
        sequence: 2,
        seal: write_archive(dir.path(), 2, 0, &r_p1, "native-processing", vec![rec_p1]),
    };
    let (r_p2, rec_p2, _) = make_processing_record(
        &src,
        "a",
        "rp2",
        "k2",
        "a1",
        "f1",
        serde_json::json!({"n": 2}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let p2_seal = write_archive(dir.path(), 3, 2, &r_p2, "native-processing", vec![rec_p2]);
    let reader = open(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let history = vec![ns_reg.clone(), p1_reg];
    // Delete the namespace record body before opening the lookup so epoch matches:
    // because p1 already satisfies f1, ns body is never read.
    let store = open_store(dir.path(), false).unwrap();
    store
        .database()
        .write_batch(
            &[WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key: record_key(&ns_reg.seal.storage_key, 1).unwrap(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    let verified = reader
        .start_processing_verification(&p2_seal, &src.case_id, &history)
        .unwrap()
        .advance(&cancel, None)
        .unwrap()
        .unwrap();
    let mut visited = 0;
    verified
        .processing
        .unwrap()
        .visit_batches(&mut |rows| {
            assert_eq!(rows[0].historical_parents, &[true]);
            visited += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(visited, 1);

    // Now test a parent resolved ONLY from namespace (and body tamper fails).
    let src2 = source("ns-only");
    let (r_ns2, rec_ns2, _) = make_namespace_record(&src2, "b", "rns2", "only-f", 0);
    let ns2_reg = Registration {
        intent: "ns2".into(),
        sequence: 5,
        seal: write_archive(dir.path(), 4, 0, &r_ns2, "namespace", vec![rec_ns2]),
    };
    let (r_t2, rec_t2, _) = make_processing_record(
        &src2,
        "b",
        "rt2",
        "kt2",
        "at2",
        "only-f",
        serde_json::json!({"n": 1}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let t2_seal = write_archive(dir.path(), 5, 0, &r_t2, "native-processing", vec![rec_t2]);
    let hist2 = vec![ns2_reg];
    let verified2 = reader
        .start_processing_verification(&t2_seal, &src2.case_id, &hist2)
        .unwrap()
        .advance(&cancel, None)
        .unwrap()
        .unwrap();
    let mut visited2 = 0;
    verified2
        .processing
        .unwrap()
        .visit_batches(&mut |rows| {
            assert_eq!(rows[0].historical_parents, &[true]);
            visited2 += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(visited2, 1);
}

#[test]
fn processing_seal_handoff_reuses_index_once_and_rejects_missing_record() {
    let dir = tempfile::tempdir().unwrap();
    let src = source("handoff");
    let (receipt, rec, _) = make_processing_record(
        &src,
        "c",
        "rh",
        "kh",
        "ah",
        "fh",
        serde_json::json!({"ok": true}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let mut writer = ArchiveWriter::begin(
        dir.path(),
        &format!("{:064x}", 1),
        0,
        &receipt,
        "native-processing",
        1,
    )
    .unwrap();
    writer
        .append_with_assertion_history(rec, |_, _| Ok(None))
        .unwrap();
    let reader = open(dir.path()).unwrap();
    let seal = writer
        .seal_for_publication(&receipt, "native-processing", reader.as_ref())
        .unwrap();
    let cancel = AtomicBool::new(false);
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let verified = reader
        .start_processing_verification(&seal, &src.case_id, &[])
        .unwrap()
        .advance(&cancel, None)
        .unwrap()
        .unwrap();
    let fresh_scans = persistence_fjall::instrumentation::snapshot().scan_calls;
    persistence_fjall::instrumentation::disable();
    assert_eq!(
        fresh_scans, 1,
        "fresh processing verification scans records once and reuses sealed index"
    );
    drop(verified.proof.hold_for_commit().unwrap());

    // Delete record body after sealing: even on a fresh seal handoff, RecordScan catches it.
    let (receipt2, rec2, _) = make_processing_record(
        &src,
        "d",
        "rh2",
        "kh2",
        "ah2",
        "fh2",
        serde_json::json!({"ok": true}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let mut writer2 = ArchiveWriter::begin(
        dir.path(),
        &format!("{:064x}", 2),
        0,
        &receipt2,
        "native-processing",
        1,
    )
    .unwrap();
    writer2
        .append_with_assertion_history(rec2, |_, _| Ok(None))
        .unwrap();
    let seal2 = writer2
        .seal_for_publication(&receipt2, "native-processing", reader.as_ref())
        .unwrap();
    let store = open_store(dir.path(), false).unwrap();
    store
        .database()
        .write_batch(
            &[WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key: record_key(&seal2.storage_key, 1).unwrap(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    assert!(reader
        .start_processing_verification(&seal2, &src.case_id, &[])
        .unwrap()
        .advance(&cancel, None)
        .is_err());
}

#[test]
fn compact_output_store_spills_across_buckets_preserving_order() {
    let dir = tempfile::tempdir().unwrap();
    let src = source("spill");
    let generation = GenerationRef::new(src.clone(), "e".repeat(64)).unwrap();
    let subj = EvidenceRef::artifact(generation.clone(), ArtifactId("art".into())).unwrap();
    let file = EvidenceRef::file(generation.clone(), FileEntryId("f".into())).unwrap();
    let src_ref = EvidenceRef::source_revision(src.clone()).unwrap();
    // Subject 0 appears in buckets 0 and 7 (mask = 0b1000_0001).
    let mut store = CompactOutputStore::with_limit(dir.path(), vec![0b1000_0001, 0b0000_0010], 1);
    for seq in [10u64, 20, 30] {
        let assertion = EvidenceRef::assertion(
            domain::evidence_lineage::AssertionIdentity::new(
                &src.case_id,
                format!("k-{seq}"),
                format!("evidence-assertion-version-v1-{seq:064x}"),
            )
            .unwrap(),
        )
        .unwrap();
        store
            .push(
                0,
                &assertion,
                &[file.clone(), src_ref.clone()],
                LineageRelationKind::ContentDependency,
                seq,
            )
            .unwrap();
    }
    assert!(store.is_spilled());
    let gens = store.generations().to_vec();
    let b0 = store.load_bucket(0).unwrap();
    let b7 = store.load_bucket(7).unwrap();
    let b1 = store.load_bucket(1).unwrap();
    assert!(b1.is_empty());
    let seqs0: Vec<u64> = b0[&0].iter().map(|o| o.ledger_sequence).collect();
    let seqs7: Vec<u64> = b7[&0].iter().map(|o| o.ledger_sequence).collect();
    assert_eq!(seqs0, [10, 20, 30]);
    assert_eq!(seqs7, [10, 20, 30]);
    // Verify wire round-trip via encode_compact -> decode without EvidenceRef rebuilds.
    let mut writer = super::super::registration::RegistrationWriter::open(dir.path()).unwrap();
    let exec = domain::evidence_lineage::ExecutionEvidenceLink::new(
        EvidenceRef::assertion(
            domain::evidence_lineage::AssertionIdentity::new(
                &src.case_id,
                "target-k",
                format!("evidence-assertion-version-v1-{:064x}", 99),
            )
            .unwrap(),
        )
        .unwrap(),
        "run",
        "work",
        StructureAttemptRef {
            attempt_id: "attempt".into(),
            owner: "owner".into(),
        },
        VerificationClaim::new(
            ReceiptRef::new(ReceiptKind::SnapshotAnalysis, generation.clone(), "rcpt").unwrap(),
            VerificationKind::MetadataAnalysis,
            EvidenceScope::subject(),
            None,
        )
        .unwrap(),
    )
    .unwrap();
    writer.set_execution(exec).unwrap();
    let parents = [super::super::verification::demand::UniqueParent {
        canonical_id: file.canonical_id_str().to_owned(),
        file_entry_id: FileEntryId("f".into()),
    }];
    writer
        .push_compact_row(
            &generation,
            "target-k",
            &format!("evidence-assertion-version-v1-{:064x}", 99),
            0,
            "art",
            &[
                super::super::verification::demand::InputSlot::Parent(0),
                super::super::verification::demand::InputSlot::Other(0),
            ],
            &parents,
            std::slice::from_ref(&src_ref),
            vec![true, false],
            Some(&b0[&0]),
            &gens,
        )
        .unwrap();
    let finished = writer.finish(1).unwrap();
    use persistence_sqlite::repositories::VerifiedArchiveRecords;
    finished
        .visit_batches(&mut |rows| {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].subject, &subj);
            assert_eq!(rows[0].fixed_inputs, &[file.clone(), src_ref.clone()]);
            assert_eq!(rows[0].historical_parents, &[true, false]);
            let outputs = rows[0].historical_outputs.unwrap();
            assert_eq!(outputs.len(), 3);
            assert_eq!(outputs[0].ledger_sequence, 10);
            assert_eq!(outputs[0].subject, subj);
            assert_eq!(outputs[0].fixed_inputs, vec![file.clone(), src_ref.clone()]);
            Ok(())
        })
        .unwrap();
}

#[test]
fn exhausted_filter_budget_still_finds_exact_fjall_entries() {
    let dir = tempfile::tempdir().unwrap();
    let src = source("no-filter");
    let (receipt, rec, _) = make_processing_record(
        &src,
        "f",
        "rf",
        "kf",
        "af",
        "ff",
        serde_json::json!({"ok": true}),
        LineageRelationKind::ContentDependency,
        0,
    );
    let version_id = rec.version.identity().version_id().to_owned();
    let reg = Registration {
        intent: "nf".into(),
        sequence: 9,
        seal: write_archive(dir.path(), 1, 0, &receipt, "native-processing", vec![rec]),
    };
    let reader = open(dir.path()).unwrap();
    let typed = (reader.as_ref() as &dyn std::any::Any)
        .downcast_ref::<Reader>()
        .unwrap();
    // Insert verified slot explicitly with filter = None (simulates exhausted 16 MiB budget).
    let store = open_store(dir.path(), false).unwrap();
    let epoch = store.database().meta_mutation_epoch();
    typed
        .lookup
        .borrow_mut()
        .insert_verified_slot(epoch, reg.seal.clone(), None)
        .unwrap();
    let cancel = AtomicBool::new(false);
    let lookup = reader
        .prepare_scoped_lookup(
            std::slice::from_ref(&reg),
            std::slice::from_ref(&reg),
            &cancel,
        )
        .unwrap();
    assert_eq!(lookup.lookup_version(&version_id).unwrap().unwrap().0, 9);
    assert!(lookup.lookup_version("absent").unwrap().is_none());
}

#[test]
fn extract_namespace_file_handles_field_order_and_rejects_wrong_receipt() {
    let src = source("ns-decode");
    let (receipt, rec, file) = make_namespace_record(&src, "a", "ns-rcpt", "file-42", 0);
    let seal = persistence_sqlite::repositories::ArchiveSeal {
        manifest: "m".into(),
        storage_key: "s".into(),
        root: "r".into(),
        index_digest: "i".into(),
        receipt_id: receipt.id().to_owned(),
        count: 1,
        source_id: src.source_id.clone(),
        revision: src.revision,
        kind: "namespace".into(),
        prior_sequence: 0,
    };
    let encoded = serde_json::to_vec(&rec).unwrap();
    let found = super::super::verification::record_decode::extract_namespace_file(
        &seal,
        &src,
        &encoded,
        file.canonical_id_str(),
    )
    .unwrap();
    assert_eq!(found.file_entry_id, FileEntryId("file-42".into()));
    assert_eq!(&found.generation, file.generation().unwrap());
    let reordered = serde_json::json!({
        "execution": serde_json::to_value(&rec.execution).unwrap(),
        "version": {
            "definition": {
                "subject": serde_json::to_value(&file).unwrap(),
            }
        }
    });
    let found2 = super::super::verification::record_decode::extract_namespace_file(
        &seal,
        &src,
        &serde_json::to_vec(&reordered).unwrap(),
        file.canonical_id_str(),
    )
    .unwrap();
    assert_eq!(found2.file_entry_id, found.file_entry_id);
    let mut wrong_seal = seal;
    wrong_seal.receipt_id = "wrong".into();
    assert!(matches!(
        super::super::verification::record_decode::extract_namespace_file(
            &wrong_seal,
            &src,
            &encoded,
            file.canonical_id_str(),
        ),
        Err(Error::Conflict("archive execution receipt"))
    ));
}
