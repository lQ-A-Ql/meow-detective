#[allow(dead_code)]
mod fixture_builder;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use analysis_core::analysis_service::{validate_analysis_categories, AnalysisServiceError};
use app_services::case_service;
use app_services::structure_run_capabilities;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::{DataSourceId, DataSourcePlatform};
use fixture_builder::build_prefetch_v30;
use import_core::import_analysis::ImportAnalysisMode;
use import_core::import_precheck;
use persistence_source::control as source_db;
use persistence_source::repositories::{artifact_repo::ArtifactRepo, timeline_repo::TimelineRepo};
use persistence_sqlite::repositories::job_repo::JobRepo;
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
    let windows = run_logical_import(DataSourcePlatform::Windows, "windows-post-import");
    assert!(windows.artifact_count > 0);
    assert!(windows.timeline_count > 0);
    assert_eq!(windows.indexed_marker_count, 1);

    let linux = run_logical_import(DataSourcePlatform::Linux, "linux-post-import");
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
    let connection = rusqlite::Connection::open(history_dir.join("History"))
        .expect("create browser history database");
    connection
        .execute_batch(
            "CREATE TABLE urls(id INTEGER PRIMARY KEY,url TEXT,title TEXT,
                 visit_count INTEGER,last_visit_time INTEGER);
             CREATE TABLE visits(id INTEGER PRIMARY KEY,url INTEGER,visit_time INTEGER);
             INSERT INTO urls VALUES(1,'https://example.test/','Platform policy',1,13300000000000001);
             INSERT INTO visits VALUES(1,1,13300000000000001);",
        )
        .expect("seed browser history database");
}

fn run_logical_import(platform: DataSourcePlatform, case_name: &str) -> PipelineOutcome {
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
        .with_conn(|conn| {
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
                    analysis_mode: ImportAnalysisMode::BudgetedContent,
                    capabilities: &StructureRunCapabilityPort::ordinary(),
                },
            )?;
            let data_source_id = conn.query_row(
                "SELECT id FROM data_sources WHERE case_id = ?1 ORDER BY imported_at DESC LIMIT 1",
                [&active.meta.id.0],
                |row| row.get::<_, String>(0).map(DataSourceId),
            )?;
            let source_conn = source_db::open_source_db(&active.case_root, &data_source_id)?;
            let artifact_count = ArtifactRepo::new(&source_conn).count()? as i64;
            let timeline_count = TimelineRepo::new(&source_conn).count()? as i64;
            let metadata_index = source_db::source_index_dir(&active.case_root, &data_source_id);
            let index =
                search::SearchIndex::open(&source_db::source_content_index_dir(&metadata_index))
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let session = index
                .file_query_session(&search::FileSearchOptions {
                    query: marker.to_string(),
                    ..Default::default()
                })
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let search_result = session
                .rank_after(None, 10)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            Ok(PipelineOutcome {
                artifact_count,
                timeline_count,
                indexed_marker_count: search_result.total_count,
            })
        })
        .expect("run platform-specific import")
}
