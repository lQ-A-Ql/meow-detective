use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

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
    ArchiveRead, ArchiveWorkRunner, LineageArchiveRecord as NativeRecord,
    LineageArchiveRegistration as Registration, SerialArchiveWorkRunner,
};

use super::super::{open, Error};
use crate::lineage_archive::{open_store, record_key, scan::scan_until, ArchiveWriter};

struct ScopedParallelRunner;

impl ArchiveWorkRunner for ScopedParallelRunner {
    fn is_parallel(&self) -> bool {
        true
    }

    fn run_indexed(&self, count: usize, cancel: &AtomicBool, work: &(dyn Fn(usize) + Sync)) {
        if count <= 1 {
            SerialArchiveWorkRunner.run_indexed(count, cancel, work);
            return;
        }
        let chunk = count.div_ceil(4);
        std::thread::scope(|scope| {
            for start in (0..count).step_by(chunk) {
                let end = (start + chunk).min(count);
                scope.spawn(move || {
                    for idx in start..end {
                        if cancel.load(Ordering::Acquire) {
                            break;
                        }
                        work(idx);
                    }
                });
            }
        });
    }
}

fn source(id: &str) -> SourceRevisionRef {
    SourceRevisionRef {
        case_id: "p1-case".into(),
        source_id: id.into(),
        revision: 1,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_record(
    src: &SourceRevisionRef,
    gen_hex: &str,
    rcpt_id: &str,
    logical_key: &str,
    artifact_id: &str,
    file_id: &str,
    payload: serde_json::Value,
    relation: LineageRelationKind,
    pos: u32,
) -> (ReceiptRef, NativeRecord) {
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
        fixed_inputs: vec![file],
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
    )
}

type VerifiedRow = (
    EvidenceRef,
    Vec<EvidenceRef>,
    Vec<bool>,
    Option<Vec<persistence_sqlite::repositories::ArchivedOutputAssertion>>,
);

fn collect_processing_outputs(
    reader: &dyn ArchiveRead,
    seal: &persistence_sqlite::repositories::ArchiveSeal,
    case: &str,
    regs: &[Registration],
    cancel: &AtomicBool,
    runner: &dyn ArchiveWorkRunner,
) -> Vec<VerifiedRow> {
    let history = reader.prepare_scoped_lookup(regs, &[], cancel).unwrap();
    let mut verification = reader
        .start_processing_verification(seal, case, &history, regs)
        .unwrap();
    let mut out = Vec::new();
    let verified = loop {
        if let Some(done) = verification
            .advance_with_runner(
                cancel,
                None,
                &mut |_| panic!("unexpected parent callback"),
                &mut |_| panic!("unexpected subject callback"),
                runner,
            )
            .unwrap()
        {
            break done;
        }
    };
    verified
        .processing
        .unwrap()
        .visit_batches(&mut |rows| {
            for r in rows {
                out.push((
                    r.subject.clone(),
                    r.fixed_inputs.to_vec(),
                    r.historical_parents.to_vec(),
                    r.historical_outputs.map(<[_]>::to_vec),
                ));
            }
            Ok(())
        })
        .unwrap();
    out
}

#[test]
fn parallel_and_serial_processing_verification_produce_identical_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let src = source("par-verify");
    let mut hist_records = Vec::new();
    let mut target_records = Vec::new();
    let mut receipt = None;
    for i in 0..320u32 {
        let (r, rec) = make_record(
            &src,
            "a",
            "r-hist",
            &format!("hist-{i}"),
            &format!("art-{}", i % 160),
            &format!("file-{}", i % 80),
            serde_json::json!({ "seq": i }),
            LineageRelationKind::ContentDependency,
            i,
        );
        receipt = Some(r);
        hist_records.push(rec);
    }
    let receipt = receipt.unwrap();
    let mut hist_writer = ArchiveWriter::begin(
        dir.path(),
        &format!("{:064x}", 1),
        0,
        &receipt,
        "native-processing",
        hist_records.len() as u64,
    )
    .unwrap();
    hist_writer
        .append_batch_with_runner(
            hist_records,
            |_, _| Ok(None),
            &AtomicBool::new(false),
            &ScopedParallelRunner,
        )
        .unwrap();
    let hist_seal = hist_writer.seal(&receipt, "native-processing").unwrap();

    let mut t_receipt = None;
    for i in 0..300u32 {
        let (r, rec) = make_record(
            &src,
            "a",
            "r-target",
            &format!("target-{i}"),
            &format!("art-{}", i % 160),
            &format!("file-{}", i % 80),
            serde_json::json!({ "t": i }),
            LineageRelationKind::ContentDependency,
            i,
        );
        t_receipt = Some(r);
        target_records.push(rec);
    }
    let t_receipt = t_receipt.unwrap();
    let mut t_writer = ArchiveWriter::begin(
        dir.path(),
        &format!("{:064x}", 2),
        10,
        &t_receipt,
        "native-processing",
        target_records.len() as u64,
    )
    .unwrap();
    t_writer
        .append_batch_with_runner(
            target_records,
            |_, _| Ok(None),
            &AtomicBool::new(false),
            &SerialArchiveWorkRunner,
        )
        .unwrap();
    let target_seal = t_writer.seal(&t_receipt, "native-processing").unwrap();

    let regs = vec![Registration {
        intent: "hist".into(),
        sequence: 10,
        seal: hist_seal,
    }];
    let cancel = AtomicBool::new(false);
    let reader_serial = open(dir.path()).unwrap();
    let serial = collect_processing_outputs(
        reader_serial.as_ref(),
        &target_seal,
        &src.case_id,
        &regs,
        &cancel,
        &SerialArchiveWorkRunner,
    );
    let reader_parallel = open(dir.path()).unwrap();
    let parallel = collect_processing_outputs(
        reader_parallel.as_ref(),
        &target_seal,
        &src.case_id,
        &regs,
        &cancel,
        &ScopedParallelRunner,
    );
    assert_eq!(serial.len(), 300);
    assert_eq!(parallel, serial);
}

#[test]
fn parallel_and_serial_writer_batch_match_including_aba_duplicates() {
    let dir_s = tempfile::tempdir().unwrap();
    let dir_p = tempfile::tempdir().unwrap();
    let src = source("aba");
    let (receipt, a1) = make_record(
        &src,
        "a",
        "r1",
        "same-key",
        "art-a",
        "f1",
        serde_json::json!({ "v": 1 }),
        LineageRelationKind::ContentDependency,
        0,
    );
    let (_, b1) = make_record(
        &src,
        "a",
        "r1",
        "same-key",
        "art-b",
        "f2",
        serde_json::json!({ "v": 2 }),
        LineageRelationKind::ContentDependency,
        1,
    );
    // Exact A repeat after B (ABA).
    let a2 = a1.clone();
    let batch = vec![a1.clone(), b1.clone(), a2];

    let mut ws = ArchiveWriter::begin(
        dir_s.path(),
        &format!("{:064x}", 7),
        0,
        &receipt,
        "native-processing",
        3,
    )
    .unwrap();
    for rec in batch.clone() {
        ws.append_with_assertion_history(rec, |_, _| Ok(None))
            .unwrap();
    }
    let seal_s = ws.seal(&receipt, "native-processing").unwrap();

    let mut wp = ArchiveWriter::begin(
        dir_p.path(),
        &format!("{:064x}", 7),
        0,
        &receipt,
        "native-processing",
        3,
    )
    .unwrap();
    wp.append_batch_with_runner(
        batch,
        |_, _| Ok(None),
        &AtomicBool::new(false),
        &ScopedParallelRunner,
    )
    .unwrap();
    let seal_p = wp.seal(&receipt, "native-processing").unwrap();

    assert_eq!(seal_p.root, seal_s.root);
    assert_eq!(seal_p.count, 3);
    assert_ne!(seal_p.storage_key, seal_s.storage_key);
    let read_all = |dir: &std::path::Path, seal: persistence_sqlite::repositories::ArchiveSeal| {
        let reader = open(dir).unwrap();
        let reg = Registration {
            intent: "aba".into(),
            sequence: 1,
            seal,
        };
        reader.verify(&reg).unwrap();
        let mut records = Vec::new();
        reader
            .verify_records(&reg, &mut |rec| {
                records.push(rec.clone());
                Ok(())
            })
            .unwrap();
        records
    };
    let rec_s = read_all(dir_s.path(), seal_s);
    let rec_p = read_all(dir_p.path(), seal_p);
    assert_eq!(rec_p, rec_s);
    assert!(rec_p[0].first_publication);
    assert!(rec_p[0].previous.is_none());
    assert!(rec_p[1].first_publication);
    assert_eq!(
        rec_p[1].previous.as_ref(),
        Some(rec_p[0].version.identity())
    );
    assert!(!rec_p[2].first_publication);
    assert_eq!(
        rec_p[2].previous.as_ref(),
        Some(rec_p[1].version.identity())
    );

    // Same version_id with conflicting relation inside one batch must fail.
    let mut bad = a1.clone();
    bad.relation = LineageRelationKind::Observation;
    let dir_bad = tempfile::tempdir().unwrap();
    let mut wbad = ArchiveWriter::begin(
        dir_bad.path(),
        &format!("{:064x}", 8),
        0,
        &receipt,
        "native-processing",
        2,
    )
    .unwrap();
    assert!(matches!(
        wbad.append_batch_with_runner(
            vec![a1, bad],
            |_, _| Ok(None),
            &AtomicBool::new(false),
            &ScopedParallelRunner,
        ),
        Err(Error::Conflict("archive version content or relation"))
    ));
}

#[test]
fn parallel_verification_stops_on_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let src = source("cancel");
    let mut records = Vec::new();
    let mut receipt = None;
    for i in 0..64u32 {
        let (r, rec) = make_record(
            &src,
            "a",
            "r-cancel",
            &format!("k-{i}"),
            &format!("art-{i}"),
            &format!("file-{i}"),
            serde_json::json!({ "i": i }),
            LineageRelationKind::ContentDependency,
            i,
        );
        receipt = Some(r);
        records.push(rec);
    }
    let receipt = receipt.unwrap();
    let mut writer = ArchiveWriter::begin(
        dir.path(),
        &format!("{:064x}", 9),
        0,
        &receipt,
        "native-processing",
        records.len() as u64,
    )
    .unwrap();
    writer
        .append_batch_with_runner(
            records,
            |_, _| Ok(None),
            &AtomicBool::new(false),
            &SerialArchiveWorkRunner,
        )
        .unwrap();
    let seal = writer.seal(&receipt, "native-processing").unwrap();

    let reader = open(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let history = reader.prepare_scoped_lookup(&[], &[], &cancel).unwrap();
    let mut verification = reader
        .start_processing_verification(&seal, &src.case_id, &history, &[])
        .unwrap();
    struct CancellingRunner<'a>(&'a AtomicBool, Mutex<usize>);
    impl ArchiveWorkRunner for CancellingRunner<'_> {
        fn is_parallel(&self) -> bool {
            true
        }

        fn run_indexed(&self, count: usize, cancel: &AtomicBool, work: &(dyn Fn(usize) + Sync)) {
            for idx in 0..count {
                let mut seen = self.1.lock().unwrap();
                *seen += 1;
                if *seen >= 2 {
                    self.0.store(true, Ordering::Release);
                    break;
                }
                drop(seen);
                if cancel.load(Ordering::Acquire) {
                    break;
                }
                work(idx);
            }
        }
    }
    let runner = CancellingRunner(&cancel, Mutex::new(0));
    let outcome = verification.advance_with_runner(
        &cancel,
        None,
        &mut |_| Ok(vec![]),
        &mut |_| Ok(Default::default()),
        &runner,
    );
    assert!(matches!(
        outcome,
        Err(Error::Database(persistence_sqlite::DbError::ReadCancelled))
    ));
}

#[test]
fn scan_until_yields_on_256kib_byte_threshold_before_32_rows() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path(), true).unwrap();
    let payload = vec![b'x'; 96 * 1024];
    let actions: Vec<_> = (1..=10u64)
        .map(|ord| WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key: record_key("scope-bytes", ord).unwrap(),
            value: payload.clone(),
        })
        .collect();
    store
        .database()
        .write_batch(&actions, PersistMode::SyncAll)
        .unwrap();
    let snapshot = store.database().read_snapshot();
    let mut seen = 0usize;
    let mut after = None;
    let expired = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    let done = scan_until(
        &snapshot,
        "lineage.record.v1",
        "scope-bytes",
        &mut after,
        Some(expired),
        |_, _| {
            seen += 1;
            Ok(())
        },
    )
    .unwrap();
    assert!(!done);
    // 3 * 96 KiB = 288 KiB >= 256 KiB -> yields at row 3, well before row 32.
    assert_eq!(seen, 3);
    assert!(after.is_some());
}
