use super::*;
use crate::import_pipeline::profile::PhaseRecorder;

#[test]
fn native_phase_recorder_publishes_after_later_locals_without_recording_unfinished_work() {
    struct LaterLocal(ImportProfiler);
    impl Drop for LaterLocal {
        fn drop(&mut self) {
            assert!(!self
                .0
                .report()
                .samples
                .iter()
                .any(|s| s.phase == Phase::MftRead));
        }
    }
    let profiler = ImportProfiler::default();
    {
        let mut phase = PhaseRecorder::new(Some(profiler.clone()), None);
        let _local = LaterLocal(profiler.clone());
        let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/native-phase-recorder");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let path = root.path().join("records.bin");
        phase
            .measure(Phase::MftRead, || -> std::io::Result<()> {
                std::fs::write(&path, b"actual native phase record")?;
                assert_eq!(std::fs::read(&path)?, b"actual native phase record");
                Ok(())
            })
            .unwrap();
    }
    let samples = profiler.report().samples;
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].phase, Phase::MftRead);
    assert_eq!(samples[0].state, State::Completed);
    assert!(samples[0].elapsed_ns.is_some());
    assert!(!samples[0].inclusive);
    let empty = ImportProfiler::default();
    drop(PhaseRecorder::new(Some(empty.clone()), None));
    assert!(empty.report().samples.is_empty());
}

#[test]
fn buffered_payload_gauges_use_partition_maximum_instead_of_parallel_sum() {
    let profiler = ImportProfiler::default();
    for (partition, batches, records) in [(0, 4, 40000), (1, 2, 20000)] {
        profiler.record(
            Some(partition),
            Phase::MftReadParseWall,
            Some(Duration::from_secs(1)),
            State::Completed,
            Counters {
                buffered_batches: Some(batches),
                buffered_records: Some(records),
                updated_main_rows: Some(records),
                sampled_wal_bytes: Some(records * 10),
                ..Default::default()
            },
        );
    }
    let report = profiler.report();
    let aggregate = &report.partition_aggregates[0];
    assert_eq!(aggregate.max_buffered_batches, Some(4));
    assert_eq!(aggregate.max_buffered_records, Some(40000));
    assert_eq!(aggregate.main_table_updated_rows, Some(60000));
    assert_eq!(aggregate.sampled_wal_max_bytes, Some(400000));
    assert_eq!(aggregate.elapsed_ns, Some(2_000_000_000));
    assert!(aggregate.inclusive);
}

fn sample_wal_size(conn: &(impl persistence_source::SourceReadAccess + ?Sized)) -> Option<u64> {
    let path = conn
        .database_path()
        .filter(|path| !path.as_os_str().is_empty() && path != std::path::Path::new(":memory:"))?;
    std::fs::metadata(format!("{}-wal", path.display()))
        .ok()
        .map(|metadata| metadata.len())
}

#[test]
fn wal_observation_distinguishes_unavailable_from_existing_wal_file_size() {
    let memory = persistence_source::test_fixtures::bare_source_session().unwrap();
    assert_eq!(sample_wal_size(&memory), None);
    let temporary = crate::tests::support::native_processing::workspace();
    let path = temporary.path().join("observed.db");
    let conn = persistence_source::test_fixtures::wal_observation_session(&path).unwrap();
    assert_eq!(sample_wal_size(&conn), None);
    persistence_source::test_fixtures::populate_wal_observation(&conn).unwrap();
    let actual = std::fs::metadata(temporary.path().join("observed.db-wal"))
        .unwrap()
        .len();
    assert!(actual > 0);
    assert_eq!(sample_wal_size(&conn), Some(actual));
}

#[test]
fn reused_profiler_does_not_publish_a_single_process_window_for_multiple_workflows() {
    let profiler = ImportProfiler::default();
    let usage = source_kernel::runtime_resources::ProcessCounterSnapshot::default().usage_until(
        source_kernel::runtime_resources::ProcessCounterSnapshot::default(),
        Duration::from_secs(1),
    );
    profiler.record_workflow(Duration::from_secs(1), State::Completed, usage.clone());
    assert!(profiler.report().process_usage.is_some());
    profiler.record_workflow(Duration::from_secs(1), State::Completed, usage.clone());
    profiler.record_workflow(Duration::from_secs(1), State::Completed, usage);
    assert!(profiler.report().process_usage.is_none());
}

#[test]
fn import_parent_measurements_include_their_exclusive_children() {
    let profiler = ImportProfiler::default();
    for phase in [
        Phase::Workflow,
        Phase::Catalog,
        Phase::Enumeration,
        Phase::MftRead,
        Phase::Checkpoint,
    ] {
        profiler.record(
            None,
            phase,
            Some(Duration::from_secs(1)),
            State::Completed,
            Counters::default(),
        );
    }
    for sample in profiler.report().samples {
        assert_eq!(
            sample.inclusive,
            matches!(
                sample.phase,
                Phase::Workflow | Phase::Catalog | Phase::Enumeration
            )
        );
    }
}

#[test]
fn partition_work_is_aggregated_without_double_counting_source_wall_time() {
    let profiler = ImportProfiler::default();
    profiler.record(
        None,
        Phase::Enumeration,
        Some(Duration::from_secs(2)),
        State::Completed,
        Counters::default(),
    );
    for partition in [1, 2] {
        let mut local = PhaseRecorder::new(Some(profiler.clone()), Some(partition));
        local.record_duration(
            Phase::MftRead,
            Some(Duration::from_secs(3)),
            State::Completed,
        );
        local.count(
            Phase::MftRead,
            Counters {
                scanned: 100,
                bytes: 1024 * 1024,
                ..Default::default()
            },
        );
    }
    let report = profiler.report();
    let total = &report.partition_aggregates[0];
    assert_eq!(total.elapsed_ns, Some(6_000_000_000));
    assert_eq!(total.scanned_records, 200);
    assert_eq!(total.records_per_sec, Some(200.0 / 6.0));
    assert_eq!(total.logical_mb_per_sec, Some(2.0 / 6.0));
    assert_eq!(report.samples.len(), 3);
    assert_eq!(report.samples[0].elapsed_ns, Some(2_000_000_000));
    assert!(report.samples[0].inclusive);
    assert!(total.physical_bytes_read.is_none());
}

#[test]
fn missing_and_zero_duration_are_not_successful_zero_throughput() {
    let profiler = ImportProfiler::default();
    profiler.record(
        None,
        Phase::SourceIndexBuild,
        None,
        State::NotApplicable,
        Counters::default(),
    );
    profiler.record(
        Some(1),
        Phase::MftRead,
        Some(Duration::ZERO),
        State::Completed,
        Counters {
            scanned: 100,
            ..Default::default()
        },
    );
    let report = profiler.report();
    assert_eq!(report.samples[0].state, State::NotApplicable);
    assert_eq!(report.samples[0].elapsed_ns, None);
    assert!(report
        .samples
        .iter()
        .all(|sample| sample.records_per_sec.is_none()));
}

#[test]
fn disabled_profiling_preserves_operation_and_error() {
    let mut recorder = PhaseRecorder::new(None, Some(1));
    let root = crate::tests::support::native_processing::workspace();
    let missing = root.path().join("missing-unprofiled-evidence.bin");
    let expected = std::fs::File::open(&missing).unwrap_err();
    let error = recorder
        .measure(Phase::MftRead, || std::fs::File::open(&missing))
        .unwrap_err();
    assert_eq!(error.kind(), expected.kind());
    assert_eq!(error.raw_os_error(), expected.raw_os_error());
    assert_eq!(error.to_string(), expected.to_string());
    let profiler = ImportProfiler::default();
    assert!(profiler.report().samples.is_empty());
}

#[test]
fn failures_and_cancellation_are_retained_in_partition_aggregates() {
    let profiler = ImportProfiler::default();
    let mut recorder = PhaseRecorder::new(Some(profiler.clone()), Some(7));
    let root = crate::tests::support::native_processing::workspace();
    let missing = root.path().join("missing-evidence.bin");
    let error = recorder
        .measure(Phase::MftRead, || std::fs::File::open(&missing))
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    let token = std::sync::atomic::AtomicBool::new(true);
    let cancelled = recorder
        .measure(Phase::Enumeration, || {
            evidence_core::reader::check_read_control(&token, None)
        })
        .unwrap_err();
    assert_eq!(cancelled.kind(), std::io::ErrorKind::Interrupted);
    recorder.cancel(Phase::Enumeration);
    drop(recorder);
    let report = profiler.report();
    let read = report
        .samples
        .iter()
        .find(|sample| sample.phase == Phase::MftRead)
        .unwrap();
    assert_eq!(read.state, State::Failed);
    assert_eq!(read.failures, 1);
    assert_eq!(read.logical_bytes_read, 0);
    let enumeration = report
        .samples
        .iter()
        .find(|sample| sample.phase == Phase::Enumeration)
        .unwrap();
    assert_eq!(enumeration.state, State::Cancelled);
    assert_eq!(enumeration.failures, 0);
    assert!(!serde_json::to_string(&report)
        .unwrap()
        .contains(&missing.to_string_lossy().into_owned()));
}
