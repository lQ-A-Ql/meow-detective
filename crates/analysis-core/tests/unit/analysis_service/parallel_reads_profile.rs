use super::*;
use std::{sync::Barrier, time::Instant};

#[test]
#[ignore = "requires an explicit retained PVE case"]
fn retained_rbd_candidates_reuse_worker_sessions_and_match_source_bytes() {
    let root = std::path::PathBuf::from(
        std::env::var_os("FORENSICS_PVE_RBD_CASE_ROOT").expect("explicit retained case"),
    );
    let case = persistence_sqlite::open_existing_case_read_only(&root.join("app.db")).unwrap();
    let case_id = CaseRepo::new(&case).list_all().unwrap().remove(0).id;
    let source = DataSourceRepo::new(&case)
        .find_by_case(&case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.kind == DataSourceKind::CephRbd)
        .unwrap();
    let connection =
        persistence_source::control::open_registered_source_db_read_only(&case, &root, &source.id)
            .unwrap();
    let discovered = crate::analysis_service::discover_evidence_candidates(&connection).unwrap();
    let mut eligible = discovered["LinuxArtifacts"]
        .iter()
        .filter(|file| file.path.ends_with(".php") && file.size > 0 && file.size <= 65536)
        .cloned()
        .collect::<Vec<_>>();
    eligible.sort_by(|left, right| left.path.cmp(&right.path));
    assert!(eligible.len() >= 96);
    let candidates = (0..96)
        .map(|index| eligible[index * eligible.len() / 96].clone())
        .collect::<Vec<_>>();
    let reference = SourceRevisionRepo::new(&case)
        .current(&case_id.0, &source.id.0)
        .unwrap()
        .0;
    let scope =
        evidence_access::source_runtime::content::acquire_catalog_scope(&case, &root, &reference)
            .unwrap();
    let publication =
        source_kernel::source_runtime::SourcePublicationLease::acquire_verified_scope(
            scope.clone(),
        )
        .unwrap();
    let reads = ParallelArtifactReads::new(
        &case,
        &root,
        &AnalysisSourceReadRuntime::default(),
        publication,
        Arc::new(AtomicBool::new(false)),
        scope,
    )
    .unwrap();
    let mut serial = reads
        .bind(SourceReadContext::new_bound(&connection, &case, &root, reads.scope.clone()).unwrap())
        .unwrap();
    let expected = candidates
        .iter()
        .map(|candidate| {
            let CandidateSource::Bytes(bytes) = super::super::super::candidate_reader::read(
                &mut serial,
                candidate,
                candidate.size as usize,
            )
            .unwrap() else {
                panic!("PHP candidate must return bytes")
            };
            bytes
        })
        .collect::<Vec<_>>();
    for workers in [1, 4, 16] {
        measure(&reads, &candidates, &expected, workers);
    }
}

fn measure(
    reads: &ParallelArtifactReads,
    candidates: &[EvidenceCandidate],
    expected: &[Vec<u8>],
    workers: usize,
) {
    let barrier = Barrier::new(workers + 1);
    let process = source_kernel::runtime_resources::ProcessCounterSnapshot::capture();
    let started = Instant::now();
    std::thread::scope(|scope| {
        let handles = (0..workers)
            .map(|worker| {
                let barrier = &barrier;
                scope.spawn(move || {
                    persistence_source::fjall::instrumentation::enable();
                    persistence_source::fjall::instrumentation::reset();
                    barrier.wait();
                    for _ in 0..3 {
                        for index in (worker..candidates.len()).step_by(workers) {
                            let file = &candidates[index];
                            let CandidateSource::Bytes(bytes) =
                                reads.open(file, file.size as usize).unwrap()
                            else {
                                panic!("PHP candidate must return bytes")
                            };
                            assert_eq!(bytes, expected[index], "{}", file.path);
                        }
                    }
                    let counters = persistence_source::fjall::instrumentation::snapshot();
                    assert_eq!(counters.written_actions, 0);
                    counters
                })
            })
            .collect::<Vec<_>>();
        barrier.wait();
        let counters = handles
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>();
        println!("workers={workers} counters={counters:?}");
    });
    let elapsed = started.elapsed();
    let usage = process.usage_until(
        source_kernel::runtime_resources::ProcessCounterSnapshot::capture(),
        elapsed,
    );
    let mut filesystem = evidence_core::FileSystemReadMetrics::default();
    for session in reads.sessions.lock().unwrap().iter() {
        filesystem.merge(session.filesystem_read_metrics());
    }
    assert!(reads.metrics.session_opens.load(Ordering::Relaxed) <= workers as u64);
    println!(
        "workers={workers} files=288 elapsed_us={} usage={usage:?} filesystem={:?} rados={:?}",
        elapsed.as_micros(),
        filesystem,
        reads.prepared_rbd.as_ref().unwrap().read_metrics()
    );
}
