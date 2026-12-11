use analysis_core::analysis_service;
use app_services::{case_service, structure_run_capabilities};
use domain::{DataSourceId, DataSourcePlatform};
use import_core::{import_analysis::ImportAnalysisMode, import_precheck};
use persistence_source::control as source_db;
use persistence_source::fjall::instrumentation;
use persistence_sqlite::repositories::{datasource_repo::DataSourceRepo, job_repo::JobRepo};
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};
use structure_run_capabilities::StructureRunCapabilityPort;

#[path = "support/analysis_baseline_case.rs"]
mod baseline_case;
#[path = "support/bound_analysis.rs"]
mod bound_analysis;
#[path = "support/bound_analysis_baseline.rs"]
mod bound_analysis_baseline;
#[path = "support/confirmed_analysis.rs"]
mod confirmed_analysis;
#[path = "support/managed_capabilities.rs"]
mod managed_capabilities;
#[path = "support/unified_import_fixture.rs"]
mod unified_import;

#[path = "analysis_generation_reuse/published_read.rs"]
mod published_read;

fn init_test_tracing() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .with_thread_ids(true)
            .with_thread_names(true)
            .with_ansi(false)
            .with_test_writer()
            .init();
    });
}

#[test]
fn repeated_runtime_linux_artifacts_preserve_confirmed_generation_and_cached_summary() {
    let workspace = baseline_case::workspace();
    let case = baseline_case::AnalysisCase::new(
        &workspace.path().join("case"),
        &workspace.path().join("evidence"),
        &uuid::Uuid::new_v4().to_string(),
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let first = confirmed_analysis::artifacts(
        &case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
        &cancel,
    );
    let receipt = || {
        persistence_sqlite::repositories::source_capability_repo::SourceCapabilityRepo::new(
            &case.connection,
        )
        .get(&case.case_id.0, &case.source_id.0, "artifacts")
        .unwrap()
        .unwrap()
        .result_receipt_id
        .unwrap()
    };
    let first_receipt = receipt();
    let source = source_db::open_registered_source_db_read_only(
        &case.connection,
        &case.root,
        &case.source_id,
    )
    .unwrap();
    let summary = analysis_service::get_linux_artifact_summary(&source, 0, 200).unwrap();
    assert_eq!(summary.bash_command_count, 2);
    let sequence = persistence_source::runtime::require_source_store(&source)
        .unwrap()
        .catalog_update_sequence()
        .unwrap();
    drop(source);
    let next = confirmed_analysis::artifacts(
        &case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
        &cancel,
    );
    let next_receipt = receipt();
    assert_ne!(next_receipt, first_receipt);
    assert_eq!(next.manifest.generation, first.manifest.generation);
    assert_eq!(
        next.manifest.artifact_revision,
        first.manifest.artifact_revision
    );
    assert_eq!(
        next.manifest.timeline_revision,
        first.manifest.timeline_revision
    );
    assert_eq!(next.counts.artifact_records, first.counts.artifact_records);
    assert_eq!(next.counts.timeline_records, first.counts.timeline_records);
    assert!(next.counts.checkpoint_hits > 0);
    assert_eq!(
        next.manifest.baseline.as_ref().unwrap().receipt_id,
        first_receipt
    );
    let source = source_db::open_registered_source_db_read_only(
        &case.connection,
        &case.root,
        &case.source_id,
    )
    .unwrap();
    let after = analysis_service::get_linux_artifact_summary(&source, 0, 200).unwrap();
    assert_eq!(after.generated_at, summary.generated_at);
    assert_eq!(after.bash_command_count, summary.bash_command_count);
    assert_eq!(
        persistence_source::runtime::require_source_store(&source)
            .unwrap()
            .catalog_update_sequence()
            .unwrap(),
        sequence,
    );
    let (revision, _) =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
            &case.connection,
        )
        .current(&case.case_id.0, &case.source_id.0)
        .unwrap();
    let stored = persistence_source::analysis_results::read_analysis_result(
        &case.root,
        &revision,
        &next_receipt,
    )
    .unwrap();
    assert_eq!(stored.receipt.source_revision, revision);
    assert_eq!(
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &case.connection,
        )
        .confirmed_snapshot(&case.case_id.0, &next_receipt)
        .unwrap()
        .as_ref(),
        Some(&stored.receipt),
    );
}

#[test]
fn unchanged_real_linux_analysis_preserves_generation_without_copy_or_writes() {
    init_test_tracing();
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../output/repair-2026-11-13/analysis/tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let directory = tempfile::tempdir_in(scratch).unwrap();
    let evidence = directory.path().join("evidence/home/investigator");
    std::fs::create_dir_all(&evidence).unwrap();
    std::fs::write(evidence.join(".bash_history"), b"pwd\nls -la\n").unwrap();
    let active =
        case_service::create_case(&directory.path().join("cases"), "generation-reuse", None)
            .unwrap();
    active
        .with_conn(|connection| {
            let job = JobRepo::new(connection).create(&active.meta.id.0, "reuse import")?;
            JobRepo::new(connection).start(&job)?;
            let config = import_precheck::prepare_import_source_config_from_path(
                directory.path().join("evidence").to_str().unwrap(),
                DataSourcePlatform::Linux,
            )
            .unwrap();
            let cancel = Arc::new(AtomicBool::new(false));
            let counts = unified_import::execute(
                connection,
                &active.meta.id,
                &active.case_root,
                config,
                &job,
                unified_import::ImportSettings {
                    cancel: &cancel,
                    max_import_workers: Some(2),
                    max_analysis_workers: Some(2),
                    analysis_mode: ImportAnalysisMode::MetadataOnly,
                    capabilities: &StructureRunCapabilityPort::ordinary(),
                },
            )
            .unwrap();
            assert_eq!(
                counts.failed_count, 0,
                "initial analysis must create reusable output"
            );
            assert_eq!(counts.status, "completed");
            managed_capabilities::assert_states(
                &active,
                domain::capability::CapabilityState::Ready,
            );
            let source_id = DataSourceRepo::new(connection)
                .find_by_case(&active.meta.id)?
                .remove(0)
                .id;
            confirmed_analysis::artifacts(
                connection,
                &active.case_root,
                &active.meta.id,
                &source_id,
                &cancel,
            );
            let source = source_db::open_registered_source_db_read_only(
                connection,
                &active.case_root,
                &source_id,
            )?;
            let before: String = source.query_row(
                "SELECT value FROM source_meta WHERE key='fjall_root'",
                [],
                |row| row.get(0),
            )?;
            drop(source);
            instrumentation::enable();
            instrumentation::reset();
            let runtime = analysis_service::AnalysisSourceReadRuntime::default();
            let mut updates = Vec::new();
            let prepared = bound_analysis::PreparedAnalysis::new(
                connection,
                &active.case_root,
                &active.meta.id,
                &source_id,
            )
            .unwrap();
            let baseline = prepared.baseline().unwrap();
            assert!(
                baseline.reference().is_some(),
                "reuse requires confirmed analysis"
            );
            let run = analysis_service::run_bound_analysis(
                &prepared.input().unwrap(),
                analysis_service::AnalysisRequest {
                    baseline: &baseline,
                    categories: &["LinuxArtifacts"],
                    runtime: &runtime,
                    cancel: Arc::new(AtomicBool::new(false)),
                    run_id: "reuse-timing",
                    browser_password: None,
                },
                |update| updates.push(update),
            )
            .unwrap();
            let counters = instrumentation::snapshot();
            let source = source_db::open_registered_source_db_read_only(
                connection,
                &active.case_root,
                &source_id,
            )?;
            let after: String = source.query_row(
                "SELECT value FROM source_meta WHERE key='fjall_root'",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(
                before, after,
                "replay outcome: {:?}; work: {:?}",
                run.dto, run.work_metrics
            );
            assert!(run.dto.checkpoint_hit_count >= 1);
            assert_eq!(counters.write_batches, 0);
            assert_eq!(counters.bytes_written, 0);
            assert!(!run
                .work_metrics
                .iter()
                .any(|work| work.stage
                    == domain::analysis_query::AnalysisWorkStageDto::GenerationClone));
            assert_completion_timing(&run, &updates);
            Ok(())
        })
        .unwrap();
}

fn assert_completion_timing(
    run: &analysis_service::AnalysisExtractionExecution,
    updates: &[domain::analysis_query::AnalysisExtractionProgressDto],
) {
    use domain::analysis_query::{AnalysisExtractionPhaseDto, AnalysisWorkStageDto};
    let stages = [
        AnalysisWorkStageDto::ResultBuilding,
        AnalysisWorkStageDto::Audit,
        AnalysisWorkStageDto::LocatorFlush,
        AnalysisWorkStageDto::Completion,
    ];
    let terminal = updates
        .iter()
        .position(|update| {
            matches!(
                update.phase,
                AnalysisExtractionPhaseDto::Completed | AnalysisExtractionPhaseDto::Failed
            )
        })
        .unwrap();
    let mut previous = 0;
    for stage in stages {
        let position = updates
            .iter()
            .position(|update| {
                update
                    .work
                    .as_ref()
                    .is_some_and(|work| work.stage == stage && work.complete)
            })
            .unwrap();
        assert!(position >= previous && position < terminal);
        previous = position;
    }
    let measured = run
        .work_metrics
        .iter()
        .filter(|work| stages.contains(&work.stage))
        .map(|work| work.elapsed_ms)
        .sum::<u64>();
    assert!(run.persistence_elapsed_ms >= measured);
    assert!(updates[terminal..]
        .iter()
        .all(|update| update.work.is_none()));
    let mut completed = std::collections::BTreeSet::new();
    for update in &updates[terminal..] {
        assert!(
            completed.insert(update.category.clone()),
            "duplicate terminal category"
        );
    }
}

fn unanalyzed_source() -> (
    tempfile::TempDir,
    source_kernel::active_case::ActiveCase,
    DataSourceId,
) {
    init_test_tracing();
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../output/repair-2026-11-13/analysis/tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let directory = tempfile::tempdir_in(scratch).unwrap();
    let evidence = directory.path().join("evidence/home/investigator");
    std::fs::create_dir_all(&evidence).unwrap();
    std::fs::write(evidence.join(".bash_history"), b"pwd\nls\n").unwrap();
    let active =
        case_service::create_case(&directory.path().join("cases"), "terminal-progress", None)
            .unwrap();
    let source = active
        .with_conn(|connection| {
            let job = JobRepo::new(connection).create(&active.meta.id.0, "metadata import")?;
            JobRepo::new(connection).start(&job)?;
            let config = import_precheck::prepare_import_source_config_from_path(
                directory.path().join("evidence").to_str().unwrap(),
                DataSourcePlatform::Linux,
            )
            .unwrap();
            let cancel = Arc::new(AtomicBool::new(false));
            let source = evidence_access::datasource_service::attach_data_source_with_storage(
                connection,
                &active.meta.id,
                &config.source_name,
                &config.source_path,
                config.kind.clone(),
                DataSourcePlatform::Linux,
                None,
            )
            .unwrap();
            import_core::native_catalog_service::build_native_catalog(
                import_core::native_catalog_service::NativeCatalogRequest {
                    connection,
                    case_id: &active.meta.id,
                    case_root: &active.case_root,
                    source: &source,
                    job_id: &job,
                    import_config: config,
                    input_policy: import_core::native_catalog_service::CatalogInputPolicy::Observe(
                        domain::structure::AcquisitionId(source.id.0.clone()),
                    ),
                    cancel: &cancel,
                    deadline_unix_ms: None,
                    max_workers: Some(2),
                    event_sink: None,
                    profiler: None,
                    validate_publication: None,
                },
            )
            .unwrap();
            Ok(source.id)
        })
        .unwrap();
    (directory, active, source)
}

fn binding(active: &source_kernel::active_case::ActiveCase, source: &DataSourceId) -> String {
    active
        .with_conn(|connection| {
            let source = source_db::open_registered_source_db_read_only(
                connection,
                &active.case_root,
                source,
            )?;
            source
                .query_row(
                    "SELECT value FROM source_meta WHERE key='fjall_root'",
                    [],
                    |row| row.get(0),
                )
                .map_err(persistence_sqlite::DbError::from)
        })
        .unwrap()
}

#[test]
fn cancelled_real_analysis_never_emits_a_buffered_completion() {
    use domain::analysis_query::{AnalysisExtractionPhaseDto, AnalysisWorkStageDto};
    let (_directory, active, source) = unanalyzed_source();
    let before = binding(&active, &source);
    let cancel = Arc::new(AtomicBool::new(false));
    let runtime = analysis_service::AnalysisSourceReadRuntime::default();
    let mut updates = Vec::new();
    let result = active
        .with_conn(|connection| {
            let prepared = bound_analysis::PreparedAnalysis::new(
                connection,
                &active.case_root,
                &active.meta.id,
                &source,
            )
            .unwrap();
            let baseline = prepared.baseline().unwrap();
            assert!(baseline.reference().is_none());
            Ok(analysis_service::run_bound_analysis(
                &prepared.input().unwrap(),
                analysis_service::AnalysisRequest {
                    baseline: &baseline,
                    categories: &["LinuxArtifacts"],
                    runtime: &runtime,
                    cancel: cancel.clone(),
                    run_id: "cancel-terminal",
                    browser_password: None,
                },
                |update| {
                    if update.work.as_ref().is_some_and(|work| {
                        work.stage == AnalysisWorkStageDto::GenerationClone && work.complete
                    }) {
                        cancel.store(true, std::sync::atomic::Ordering::Release);
                    }
                    updates.push(update);
                },
            ))
        })
        .unwrap();
    assert!(matches!(
        result,
        Err(analysis_service::AnalysisServiceError::Cancelled)
    ));
    assert_eq!(binding(&active, &source), before);
    assert!(updates
        .iter()
        .all(|update| update.phase != AnalysisExtractionPhaseDto::Completed));
}

#[test]
fn failed_real_source_read_has_one_failed_terminal_per_category() {
    use domain::analysis_query::AnalysisExtractionPhaseDto;
    let (directory, active, source) = unanalyzed_source();
    std::fs::remove_file(
        directory
            .path()
            .join("evidence/home/investigator/.bash_history"),
    )
    .unwrap();
    let runtime = analysis_service::AnalysisSourceReadRuntime::default();
    let mut updates = Vec::new();
    let run = active
        .with_conn(|connection| {
            let prepared = bound_analysis::PreparedAnalysis::new(
                connection,
                &active.case_root,
                &active.meta.id,
                &source,
            )
            .unwrap();
            let baseline = prepared.baseline().unwrap();
            assert!(baseline.reference().is_none());
            Ok(analysis_service::run_bound_analysis(
                &prepared.input().unwrap(),
                analysis_service::AnalysisRequest {
                    baseline: &baseline,
                    categories: &["LinuxArtifacts"],
                    runtime: &runtime,
                    cancel: Arc::new(AtomicBool::new(false)),
                    run_id: "failed-terminal",
                    browser_password: None,
                },
                |update| updates.push(update),
            )
            .unwrap())
        })
        .unwrap();
    assert!(run.retryable_failure_count > 0);
    assert!(updates
        .iter()
        .all(|update| update.phase != AnalysisExtractionPhaseDto::Completed));
    let mut failed = std::collections::BTreeSet::new();
    for update in updates
        .iter()
        .filter(|update| update.phase == AnalysisExtractionPhaseDto::Failed)
    {
        assert!(failed.insert(update.category.clone()));
    }
    assert!(!failed.is_empty());
}
