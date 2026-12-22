use super::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Barrier,
};

fn row(id: usize, size: u64) -> SystemdCatalogRow {
    SystemdCatalogRow {
        file_id: format!("unit-{id}"),
        source_id: "source".into(),
        partition_index: Some(0),
        path: format!("/usr/lib/systemd/system/unit-{id}.service"),
        name: format!("unit-{id}.service"),
        size,
        unix_mode: Some(0o100644),
        encrypted: false,
    }
}

#[test]
fn systemd_dependency_preparation_reads_real_files_in_parallel_once() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/systemd-inputs");
    std::fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let workers = ExtractionSchedulingPolicy::for_current_process(None)
        .worker_count
        .min(4);
    let barrier = Arc::new(Barrier::new(workers));
    let opens = Arc::new(AtomicUsize::new(0));
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let mut rows = BTreeMap::new();
    let mut expected = BTreeMap::new();
    for id in 0..workers {
        let bytes =
            format!("[Unit]\nDescription=Native unit {id}\n[Service]\nExecStart=/usr/bin/true\n")
                .into_bytes();
        let record = row(id, bytes.len() as u64);
        std::fs::write(root.path().join(&record.file_id), &bytes).unwrap();
        expected.insert(record.path.clone(), bytes);
        rows.insert(record.path.clone(), record);
    }
    let mut read = |candidate: &EvidenceCandidate, _: usize| {
        let path = root.path().join(&candidate.file_id.0);
        let barrier = barrier.clone();
        let active = active.clone();
        let peak = peak.clone();
        let opens = opens.clone();
        Ok(CandidateSource::Deferred(Box::new(move || {
            let file = std::fs::File::open(path)?;
            opens.fetch_add(1, Ordering::SeqCst);
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            barrier.wait();
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(CandidateSource::Reader(Box::new(file)))
        })))
    };
    let inputs = prepare(&rows, &AtomicBool::new(false), &mut read, Some(workers)).unwrap();
    assert_eq!(inputs.bytes, expected);
    assert_eq!(opens.load(Ordering::SeqCst), workers);
    assert_eq!(peak.load(Ordering::SeqCst), workers);
}

#[test]
fn unreadable_systemd_dependencies_remain_diagnostics_and_cancellation_stops_preparation() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/systemd-inputs");
    std::fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let path = root.path().join("oversized.service");
    std::fs::write(&path, vec![b'#'; 1_048_577]).unwrap();
    let rows = BTreeMap::from([(
        "/usr/lib/systemd/system/unit-0.service".into(),
        row(0, path.metadata().unwrap().len()),
    )]);
    let opens = AtomicUsize::new(0);
    let mut read = |_: &EvidenceCandidate, _: usize| {
        opens.fetch_add(1, Ordering::Relaxed);
        std::fs::File::open(&path)
            .map(|file| CandidateSource::Reader(Box::new(file)))
            .map_err(evidence_access::file_service::FileServiceError::Io)
    };
    let inputs = prepare(&rows, &AtomicBool::new(false), &mut read, None).unwrap();
    assert!(inputs.read(rows.keys().next().unwrap(), 1024).is_err());
    assert!(inputs.bytes.is_empty());
    assert_eq!(opens.load(Ordering::Relaxed), 0);
    assert!(matches!(
        prepare(&rows, &AtomicBool::new(true), &mut read, None),
        Err(AnalysisServiceError::Cancelled)
    ));
    assert_eq!(opens.load(Ordering::Relaxed), 0);
}

#[cfg(windows)]
#[test]
fn native_unit_read_failure_does_not_become_a_successful_parser_diagnostic() {
    use std::os::windows::fs::OpenOptionsExt;
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/systemd-inputs");
    std::fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let path = root.path().join("locked.service");
    let bytes = b"[Unit]\nDescription=Locked evidence\n[Service]\nExecStart=/usr/bin/true\n";
    std::fs::write(&path, bytes).unwrap();
    let _exclusive = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let rows = BTreeMap::from([(
        "/usr/lib/systemd/system/unit-0.service".into(),
        row(0, bytes.len() as u64),
    )]);
    let mut read = |_: &EvidenceCandidate, _: usize| {
        let path = path.clone();
        Ok(CandidateSource::Deferred(Box::new(move || {
            std::fs::File::open(path)
                .map(|file| CandidateSource::Reader(Box::new(file)))
                .map_err(evidence_access::file_service::FileServiceError::Io)
        })))
    };
    assert!(matches!(
        prepare(&rows, &AtomicBool::new(false), &mut read, None),
        Err(AnalysisServiceError::Read(_))
    ));
}

#[test]
fn systemd_open_busy_keeps_the_resource_error_in_both_reader_modes() {
    use evidence_access::file_service::FileServiceError;
    use source_kernel::resources::ResourceError;
    let record = row(0, 1);
    let rows = BTreeMap::from([(record.path.clone(), record)]);
    for deferred in [false, true] {
        let busy = || FileServiceError::Io(ResourceError::Busy.into_io());
        let mut read = |_: &EvidenceCandidate, _: usize| {
            if deferred {
                Ok(CandidateSource::Deferred(Box::new(move || Err(busy()))))
            } else {
                Err(busy())
            }
        };
        match prepare(&rows, &AtomicBool::new(false), &mut read, Some(1)) {
            Err(AnalysisServiceError::Io(error)) => {
                assert!(matches!(
                    ResourceError::find(&error),
                    Some(ResourceError::Busy)
                ));
            }
            _ => panic!("systemd open did not preserve resource admission failure"),
        }
    }
}

#[test]
fn input_result_counts_real_vec_and_string_capacities() {
    use super::super::super::scheduler::RetainedResult;
    let mut bytes = Vec::with_capacity(2 * 1024 * 1024);
    bytes.push(1);
    let input = InputResult {
        path: String::with_capacity(4096),
        result: Ok(bytes),
        lease: None,
    };
    assert_eq!(
        input.retained_bytes(),
        std::mem::size_of::<InputResult>() + 4096 + 2 * 1024 * 1024
    );
}

#[test]
fn systemd_owned_vectors_keep_root_lease_until_the_input_cache_drops() {
    use source_kernel::resources::{ResourcePool, Resources};
    let pool = ResourcePool::new(Resources {
        bytes: 8 * 1024 * 1024,
        ..Resources::default()
    });
    let _scope = pool.enter();
    let record = row(0, 1);
    let rows = BTreeMap::from([(record.path.clone(), record)]);
    let mut read = |_: &EvidenceCandidate, _: usize| {
        let mut bytes = Vec::with_capacity(1024 * 1024);
        bytes.push(b'#');
        Ok(CandidateSource::Bytes(bytes))
    };
    let inputs = prepare(&rows, &AtomicBool::new(false), &mut read, Some(1)).unwrap();
    assert_eq!(inputs.total, 1024 * 1024);
    assert!(pool.snapshot().0.bytes >= 1024 * 1024);
    drop(inputs);
    assert_eq!(pool.snapshot().0.bytes, 0);
}

#[test]
fn deferred_unit_read_buffer_adds_to_task_metadata() {
    use super::super::super::scheduler::RetainedResult;
    let mut candidate = reader_candidate(&row(0, 1024));
    candidate.path.reserve(512 * 1024);
    let input: InputTask = (
        candidate.path.clone(),
        candidate,
        Box::new(|| Ok(CandidateSource::Bytes(Vec::new()))),
    );
    assert_eq!(
        input.scheduling_bytes(1024 * 1024),
        input.retained_bytes() + 1024 * 1024
    );
}

#[test]
fn unit_read_reserves_catalog_bytes_before_open_and_stops_after_one_extra_byte() {
    use source_kernel::resources::{ResourcePool, Resources};
    use std::io::{Cursor, Read};
    struct Counted {
        inner: Cursor<Vec<u8>>,
        seen: Arc<AtomicUsize>,
    }
    impl Read for Counted {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let size = self.inner.read(buf)?;
            self.seen.fetch_add(size, Ordering::Relaxed);
            Ok(size)
        }
    }

    let expected = 96 * 1024 + 13;
    let pool = ResourcePool::new(Resources {
        bytes: 2 * 1024 * 1024,
        ..Default::default()
    });
    let _scope = pool.enter();
    let record = row(0, expected as u64);
    let rows = BTreeMap::from([(record.path.clone(), record)]);
    for (length, read_bytes, success) in [
        (expected, expected, true),
        (expected + 32768, expected + 1, false),
        (expected - 1, expected - 1, false),
    ] {
        let seen = Arc::new(AtomicUsize::new(0));
        let mut read = |_: &EvidenceCandidate, _: usize| {
            assert!(pool.snapshot().0.bytes >= expected as u64);
            Ok(CandidateSource::Reader(Box::new(Counted {
                inner: Cursor::new(vec![b'#'; length]),
                seen: seen.clone(),
            })))
        };
        let result = prepare(&rows, &AtomicBool::new(false), &mut read, Some(1));
        if success {
            let inputs = result.unwrap();
            let bytes = inputs.bytes.values().next().unwrap();
            assert_eq!(bytes.len(), expected);
            assert_eq!(bytes.capacity(), expected);
        } else {
            assert!(matches!(result, Err(AnalysisServiceError::Read(_))));
        }
        assert_eq!(seen.load(Ordering::Relaxed), read_bytes);
        assert_eq!(pool.snapshot().0.bytes, 0);
    }
}

#[test]
fn unit_set_over_budget_is_rejected_before_opening_any_source() {
    let rows = (0..33)
        .map(|id| {
            let record = row(id, UNIT_BYTES as u64);
            (record.path.clone(), record)
        })
        .collect();
    let mut read = |_: &EvidenceCandidate, _: usize| -> CandidateReadResult {
        panic!("over-budget input set must not open sources");
    };
    assert!(matches!(
        prepare(&rows, &AtomicBool::new(false), &mut read, Some(1)),
        Err(AnalysisServiceError::Unsupported(reason)) if reason.contains("32 MiB")
    ));
}
