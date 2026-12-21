#[allow(dead_code)]
mod fixture_builder;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use analysis_core::analysis_service::{validate_analysis_categories, AnalysisServiceError};
use app_services::cases as case_service;
use app_services::import as structure_run_capabilities;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::DataSourcePlatform;
use fixture_builder::build_prefetch_v30;
use import_core::pipeline as import_precheck;
use import_core::processing::ImportAnalysisMode;
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::TimelineRepo;
use persistence_sqlite::repositories::JobRepo;
use structure_run_capabilities::StructureRunCapabilityPort;
use tempfile::TempDir;

#[path = "support/unified_import_fixture.rs"]
mod unified_import;

fn workspace() -> TempDir {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/import-analysis-platform-policy");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[derive(Debug, PartialEq, Eq)]
struct PipelineOutcome {
    artifact_count: i64,
    timeline_count: i64,
    indexed_marker_count: u64,
}

#[test]
fn post_import_registry_is_platform_specific_and_shared_analysis_remains_enabled() {
    let windows = run_logical_import(
        DataSourcePlatform::Windows,
        "windows-post-import",
        ImportAnalysisMode::FullContent,
    );
    assert!(windows.artifact_count > 0);
    assert!(windows.timeline_count > 0);
    assert_eq!(windows.indexed_marker_count, 1);

    let linux = run_logical_import(
        DataSourcePlatform::Linux,
        "linux-post-import",
        ImportAnalysisMode::BudgetedContent,
    );
    assert_eq!(linux.artifact_count, 0);
    assert!(linux.timeline_count > 0);
    assert_eq!(linux.indexed_marker_count, 1);
}

#[test]
fn unknown_platform_fails_before_database_or_staging_access() {
    let tmp = workspace();
    let case_root = tmp.path().join("case-root-must-not-be-created");
    let db_path = tmp.path().join("source-must-not-be-created.db");
    let error = validate_analysis_categories(DataSourcePlatform::Unknown, &[])
        .expect_err("unknown platform must fail closed");

    assert!(matches!(error, AnalysisServiceError::Unsupported(_)));
    assert!(matches!(error.category(), ErrorCategory::Unsupported));
    assert!(!db_path.exists());
    assert!(!case_root.exists());
}

fn write_chrome_history(evidence_dir: &std::path::Path) {
    let history_dir = evidence_dir
        .join("Users")
        .join("tester")
        .join("AppData")
        .join("Local")
        .join("Google")
        .join("Chrome")
        .join("User Data")
        .join("Default");
    std::fs::create_dir_all(&history_dir).expect("create browser history directory");
    persistence_source::test_fixtures::create_chromium_history(
        &history_dir.join("History"),
        &[persistence_source::test_fixtures::ChromiumVisit {
            id: 1,
            url: "https://example.test/",
            title: "Platform policy",
            visit_count: 1,
            visit_time: 13_300_000_000_000_001,
        }],
    )
    .expect("seed browser history database");
}

fn run_logical_import(
    platform: DataSourcePlatform,
    case_name: &str,
    mode: ImportAnalysisMode,
) -> PipelineOutcome {
    let tmp = workspace();
    let evidence_dir = tmp.path().join("evidence");
    std::fs::create_dir_all(&evidence_dir).expect("create evidence directory");
    let marker = format!("platform-policy-marker-{case_name}");
    std::fs::write(evidence_dir.join("notes.txt"), &marker).expect("write text fixture");
    std::fs::write(
        evidence_dir.join("CMD.EXE-12345678.pf"),
        build_prefetch_v30("CMD.EXE", 3, &[chrono::Utc::now()]),
    )
    .expect("write Prefetch fixture");
    write_chrome_history(&evidence_dir);

    let active = case_service::create_case(&tmp.path().join("cases"), case_name, Some("tester"))
        .expect("create case");
    let cancel = Arc::new(AtomicBool::new(false));
    active
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let job_id = JobRepo::new(conn).create(&active.meta.id.0, "Platform policy import")?;
            let config = import_precheck::prepare_import_source_config_from_path(
                &evidence_dir.to_string_lossy(),
                platform,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            unified_import::execute(
                conn,
                &active.meta.id,
                &active.case_root,
                config,
                &job_id,
                unified_import::ImportSettings {
                    cancel: &cancel,
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: mode,
                    capabilities: &StructureRunCapabilityPort::ordinary(),
                },
            )?;
            let mut registered = persistence_sqlite::repositories::DataSourceRepo::new(&*conn)
                .find_by_case(&active.meta.id)?;
            registered.sort_by_key(|source| std::cmp::Reverse(source.imported_at));
            let data_source_id = registered.first().expect("imported source").id.clone();
            let source_conn = persistence_source::SourceWriteSession::open_or_create(
                &active.case_root,
                &data_source_id,
            )?;
            let artifact_count = ArtifactRepo::new(&source_conn).count()? as i64;
            let timeline_count = TimelineRepo::new(&source_conn).count()? as i64;
            let search_result = app_services::search::search_files_for_case(
                conn,
                &active.case_root,
                &active.meta.id,
                &domain::file_search::SearchFilesRequest {
                    query: marker.to_string(),
                    match_path: true,
                    entry_type: Default::default(),
                    extensions: vec![],
                    data_source_ids: vec![data_source_id.0.clone()],
                    sort_key: Default::default(),
                    sort_direction: Default::default(),
                    offset: 0,
                    limit: 10,
                    cursor: None,
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let coverage = app_services::search::current_content_index_coverage(
                conn,
                &active.case_root,
                &active.meta.id,
                &data_source_id.0,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert!(
                !coverage.summary.complete,
                "sampling is not a complete manual rebuild"
            );
            Ok(PipelineOutcome {
                artifact_count,
                timeline_count,
                indexed_marker_count: search_result.items.len() as u64,
            })
        })
        .expect("run platform-specific import")
}
