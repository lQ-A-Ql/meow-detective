use std::{collections::BTreeMap, path::PathBuf, sync::atomic::AtomicBool, time::Instant};

use domain::{structure::SourceRevisionRef, CaseId};
use persistence_fjall::instrumentation;
use persistence_sqlite::{
    repositories::{DataSourceRepo, EvidenceLineageRepo},
    CaseReadSession,
};

#[test]
#[ignore = "requires a completed six-member PVE import and Ready-source replay"]
fn retained_pve_rbd_replay_proves_file_parents_from_the_verified_prefix() {
    let root = PathBuf::from(std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").unwrap());
    assert!(root.is_absolute());
    let session = CaseReadSession::open(&root.join("app.db")).unwrap();
    let case = CaseId("pve-cluster-import-regression".into());
    let sources = DataSourceRepo::new(&session).find_by_case(&case).unwrap();
    let mut images = sources.iter().filter(|item| item.name == "vm-100-disk-0");
    let image = images.next().unwrap();
    assert!(images.next().is_none());
    let source = SourceRevisionRef {
        case_id: case.0,
        source_id: image.id.0.clone(),
        revision: 1,
    };
    let mut history = EvidenceLineageRepo::new(&session)
        .archives_for_source(
            &source.case_id,
            &source.source_id,
            source.revision,
            u64::MAX,
        )
        .unwrap();
    let target = history.pop().unwrap();
    assert_eq!(target.seal.kind, "native-processing");
    assert_eq!(target.seal.count, 296_382);
    assert_eq!(history.len(), 5);
    assert!(history.iter().all(|entry| entry.sequence < target.sequence));

    let tmp_count_before = count_tmp_files(&root);
    let reader = super::open(&root).unwrap();
    let cancel = AtomicBool::new(false);
    instrumentation::enable();
    instrumentation::reset();
    let started = Instant::now();
    let lookup = reader
        .prepare_scoped_lookup(&history, &[], &cancel)
        .unwrap();
    let prepared = started.elapsed();
    let tmp_after_prepare = count_tmp_files(&root);
    assert_eq!(
        tmp_after_prepare, tmp_count_before,
        "prepare_scoped_lookup must create zero scratch SQLite files"
    );
    let started = Instant::now();
    let (_, _) = lookup
        .prepare_reference_lookup(&source, &history, &cancel)
        .unwrap();
    let scope_time = started.elapsed();
    let start = Instant::now();
    let records = reader
        .start_processing_verification(&target.seal, &source.case_id, &lookup, &history)
        .unwrap()
        .advance(
            &cancel,
            None,
            &mut |_| panic!("demand-driven verification must not call per-batch parent callback"),
            &mut |_| panic!("demand-driven verification must not call per-batch subject callback"),
        )
        .unwrap()
        .unwrap();
    let verification = start.elapsed();
    let fjall_stats = instrumentation::snapshot();
    instrumentation::disable();
    let records = records.processing.unwrap();
    let mut visited = 0u64;
    let mut by_seq: BTreeMap<u64, u64> = BTreeMap::new();
    records
        .visit_batches(&mut |rows| {
            for record in rows {
                assert_eq!(record.historical_parents, &[true]);
                let outputs = record
                    .historical_outputs
                    .expect("all RBD subjects exist in history");
                for out in outputs {
                    assert!(out.ledger_sequence < target.sequence);
                    *by_seq.entry(out.ledger_sequence).or_default() += 1;
                }
                visited += 1;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(visited, target.seal.count);
    assert_eq!(by_seq.get(&801).copied().unwrap_or(0), target.seal.count);
    assert_eq!(by_seq.get(&1353).copied().unwrap_or(0), target.seal.count);
    assert_eq!(
        by_seq.len(),
        2,
        "outputs must come strictly from 801 and 1353"
    );
    eprintln!(
        "PVE RBD facts={visited} prepare={prepared:?} scope={scope_time:?} \
         verification={verification:?} scan_calls={} scan_entries={} \
         point_reads={} bytes_read={} outputs_by_seq={by_seq:?}",
        fjall_stats.scan_calls,
        fjall_stats.scan_entries,
        fjall_stats.point_reads,
        fjall_stats.bytes_read,
    );
}

fn count_tmp_files(root: &std::path::Path) -> usize {
    std::fs::read_dir(root)
        .unwrap()
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp"))
        .count()
}
