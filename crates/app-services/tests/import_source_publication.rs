#[path = "support/import_ntfs_fixture.rs"]
#[allow(dead_code)]
mod fixture;
use app_services::cases as case_service;
use domain::import::{
    ImportPhase, ImportPhaseProgress, ImportPhaseState, IndexCacheStatus, JobCancellation,
    PartialResult, PartialResultKind, ResultFreshness,
};
use domain::source_query::DataSourceSummary;
use import_core::catalog::ImportEventSink;
use import_core::pipeline as import_precheck;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::JobRepo;
use source_kernel::source_runtime;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use structure_runtime::intake::publish_import_outcome;
use structure_runtime::intake::submit_structure_import;
use structure_runtime::intake::StructureImportRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;

struct RetireAt {
    case_id: String,
    point: RetirementPoint,
    retired: AtomicBool,
    ready: AtomicBool,
    phases: Mutex<Vec<ImportPhaseProgress>>,
    partial_results: Mutex<Vec<PartialResult>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetirementPoint {
    Merge,
    Finalize,
    Publish,
}

impl RetireAt {
    fn retire(&self) {
        if !self.retired.swap(true, Ordering::AcqRel) {
            source_runtime::invalidate_case(&self.case_id);
        }
    }
}

impl ImportEventSink for RetireAt {
    fn job_progress(&self, _: &str, _: u32, detail: &str) {
        if (self.point == RetirementPoint::Merge && detail == "Merging partitions...")
            || (self.point == RetirementPoint::Finalize && detail == "Finalizing...")
        {
            self.retire();
        }
    }
    fn partition_progress(&self, _: &str, _: &str, _: u32, _: u32, _: u32) {}
    fn data_source_imported(&self, _: &str, _: &DataSourceSummary, _: &str) {
        self.ready.store(true, Ordering::Release);
    }
    fn import_phase_progress(&self, progress: &ImportPhaseProgress) {
        self.phases.lock().unwrap().push(progress.clone());
        if self.point == RetirementPoint::Publish
            && progress.phase == domain::import::ImportPhase::Finalize
            && progress.state == domain::import::ImportPhaseState::Completed
        {
            self.retire();
        }
    }
    fn import_partial_result(&self, result: &PartialResult) {
        self.partial_results.lock().unwrap().push(result.clone());
    }
    fn cache_index_status(&self, _: &IndexCacheStatus) {}
    fn job_cancellation(&self, _: &JobCancellation) {}
}

fn reject_stale_source(point: RetirementPoint, platform: domain::DataSourcePlatform) {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/source-publication");
    std::fs::create_dir_all(&scratch).unwrap();
    let temp = tempfile::tempdir_in(scratch).unwrap();
    let image = temp.path().join("source.raw");
    std::fs::write(&image, fixture::image(96)).unwrap();
    let active =
        case_service::create_case(&temp.path().join("cases"), "source fence", None).unwrap();
    let sink = Arc::new(RetireAt {
        case_id: active.meta.id.0.clone(),
        point,
        retired: AtomicBool::new(false),
        ready: AtomicBool::new(false),
        phases: Mutex::default(),
        partial_results: Mutex::default(),
    });
    active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            let config = import_precheck::prepare_import_source_config_from_path(
                &image.to_string_lossy(),
                platform,
            )
            .unwrap();
            let job = JobRepo::new(conn).create(&active.meta.id.0, "source fence")?;
            let cancel = Arc::new(AtomicBool::new(false));
            let created = submit_structure_import(StructureImportRequest {
                connection: conn,
                case_root: &active.case_root,
                case_id: &active.meta.id,
                job_id: &job,
                client_request_key: job.0.as_str(),
                sources: vec![config],
                evidence_set: None,
                max_import_workers: Some(2),
                max_analysis_workers: Some(1),
                analysis_mode: ImportAnalysisMode::MetadataOnly,
            })
            .unwrap();
            let capabilities = app_services::import::StructureRunCapabilityPort::ordinary()
                .with_import_events(sink.clone());
            let result = execute_structure_run(StructureRunExecution {
                connection: conn,
                case_root: &active.case_root,
                active_case_id: &active.meta.id,
                owner: &created.run.registration.owner,
                cancel: &cancel,
                capabilities: &capabilities,
            });
            assert!(
                sink.retired.load(Ordering::Acquire),
                "{point:?} was not reached"
            );
            let record = persistence_sqlite::repositories::StructureRunRepo::new(conn)
                .get(&created.run.registration.owner.key)
                .unwrap()
                .unwrap();
            assert!(
                matches!(
                    record.state,
                    domain::structure::RunState::Failed | domain::structure::RunState::Interrupted
                ),
                "stale source reached successful import at {point:?}: {result:?}"
            );
            publish_import_outcome(
                conn,
                &active.case_root,
                &created.run.registration.owner,
                record.state,
            )
            .unwrap();
            let (id, state) = persistence_sqlite::test_fixtures::single_imported_source(conn)?;
            if point != RetirementPoint::Merge {
                assert_catalog_events(&sink, &job, &id);
            }
            assert_eq!(state, "failed");
            let operation_state = persistence_sqlite::repositories::StorageControlRepo::new(conn)
                .find_operation(&import_core::catalog::source_import_operation_id(&id, &job))?
                .expect("source import operation")
                .state;
            assert_eq!(
                operation_state,
                persistence_sqlite::repositories::StorageOperationState::Failed
            );
            let pending = persistence_sqlite::repositories::SourceCapabilityRepo::new(conn)
                .list_pending(&active.meta.id.0)?;
            assert!(pending.is_empty());
            assert!(!sink.ready.load(Ordering::Acquire));
            Ok(())
        })
        .unwrap();
}

fn assert_catalog_events(sink: &RetireAt, job: &domain::JobId, source: &domain::DataSourceId) {
    let phases = sink.phases.lock().unwrap();
    let enumeration = phases
        .iter()
        .find(|value| value.phase == ImportPhase::Enumerate)
        .expect("native partition enumeration emits a phase event");
    assert_eq!(enumeration.state, ImportPhaseState::Completed);
    assert_eq!(enumeration.job_id, job.0);
    assert_eq!(
        enumeration.data_source_id.as_deref(),
        Some(source.0.as_str())
    );
    assert!(enumeration.metrics.elapsed_ms.is_some());
    assert!(enumeration.metrics.workers > 0);
    assert!(enumeration.metrics.rows_processed > 0);
    assert!(enumeration.metrics.rows_per_sec.is_some());
    let merged = phases
        .iter()
        .find(|value| value.phase == ImportPhase::MergeEnumeration)
        .expect("staging merge emits a phase event");
    assert_eq!(merged.state, ImportPhaseState::Completed);
    assert!(merged.metrics.rows_processed > 0);
    assert_eq!(merged.partial_results.len(), 2);
    let partial = sink.partial_results.lock().unwrap();
    assert_eq!(partial.len(), 2);
    for (index, (kind, key)) in [
        (PartialResultKind::FileRows, "files:rows"),
        (PartialResultKind::FileTree, "files:tree"),
    ]
    .into_iter()
    .enumerate()
    {
        for result in [&merged.partial_results[index], &partial[index]] {
            assert_eq!(result.kind, kind);
            assert_eq!(result.scope_id, source.0);
            assert_eq!(result.ready_count, merged.metrics.rows_processed);
            assert_eq!(result.total_estimate, Some(merged.metrics.rows_processed));
            assert_eq!(result.query_key, format!("{key}:{}", source.0));
            assert_eq!(result.freshness, ResultFreshness::Ready);
        }
    }
}

#[test]
fn retired_generation_cannot_merge_a_completed_staging_partition() {
    reject_stale_source(RetirementPoint::Merge, domain::DataSourcePlatform::Windows);
}

#[test]
fn invalidation_inside_finalization_event_cannot_publish_ready_or_deadlock() {
    reject_stale_source(
        RetirementPoint::Finalize,
        domain::DataSourcePlatform::Windows,
    );
}

#[test]
fn invalidation_before_linux_capability_queue_cannot_publish_ready() {
    reject_stale_source(RetirementPoint::Publish, domain::DataSourcePlatform::Linux);
}
