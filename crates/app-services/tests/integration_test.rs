use app_services::cases as case_service;
use domain::report::{ExportReportRequest, ReportScope as ReportScopeDto};
use evidence_access::file_service;
use evidence_core::LogicalFsReader;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::JobRepo;
#[path = "support/source_generation.rs"]
mod source_generation;

fn open_source_connection(
    active: &source_kernel::source_db::ActiveCase,
    data_source: &domain::DataSource,
) -> Result<persistence_source::SourceWriteSession, persistence_sqlite::DbError> {
    let connection =
        persistence_source::SourceWriteSession::open_or_create(&active.case_root, &data_source.id)?;
    persistence_source::repositories::DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(&active.meta.id, data_source)?;
    Ok(connection)
}

#[test]
fn full_case_lifecycle() {
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/case-lifecycle");
    std::fs::create_dir_all(&workspace).unwrap();
    let tmp = tempfile::tempdir_in(workspace).unwrap();
    let evidence_dir = tmp.path().join("evidence");
    std::fs::create_dir_all(&evidence_dir).unwrap();
    std::fs::write(
        evidence_dir.join("readme.txt"),
        b"forensics analysis pipeline test",
    )
    .unwrap();
    std::fs::write(evidence_dir.join("config.json"), b"{\"key\": \"value\"}").unwrap();

    let cases_dir = tmp.path().join("cases");
    let active = case_service::create_case(&cases_dir, "integration-test", Some("tester")).unwrap();
    let case_id = active.meta.id.clone();

    active
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let ds_id = domain::DataSourceId(uuid::Uuid::new_v4().to_string());
            let data_source = domain::DataSource {
                id: ds_id.clone(),
                name: "test-evidence".into(),
                kind: domain::DataSourceKind::LogicalDirectory,
                source_path: evidence_dir.clone(),
                imported_at: chrono::Utc::now(),
                provenance: domain::DataSourceProvenance::unknown(),
            };

            // Insert data source record to satisfy FK
            persistence_sqlite::repositories::DataSourceRepo::new(conn).insert_with_storage(
                &case_id,
                &data_source,
                &persistence_source::control::source_storage(&data_source.id.0, None, None),
            )?;
            let mut source_conn = open_source_connection(&active, &data_source)?;

            // Import
            let fs = LogicalFsReader::open(&evidence_dir, "test-evidence")
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            let stats = file_service::enumerate_filesystem(&source_conn, &ds_id, &fs)?;
            assert!(
                stats.file_count >= 2,
                "Expected at least 2 files, got {}",
                stats.file_count
            );

            // Read files for timeline
            let repo = FileRepo::new(&source_conn);
            let roots = repo.find_roots(&ds_id)?;
            let mut all_files = Vec::new();
            let mut queue = roots;
            while let Some(f) = queue.pop() {
                if f.entry_type != domain::EntryType::Directory {
                    all_files.push(f);
                } else {
                    queue.extend(repo.find_children(&f.id)?);
                }
            }
            assert!(!all_files.is_empty());

            // Timeline
            source_generation::seal(&source_conn, &ds_id);
            let tl_count = structure_runtime::runs::materialize_file_activity(
                &mut source_conn,
                domain::DataSourcePlatform::Unknown,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .map(|projection| projection.inserted_count)
            .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert!(tl_count > 0, "Expected timeline events");

            // Report
            let output_dir = active.case_root.join("reports");
            let request = ExportReportRequest {
                case_id: active.meta.id.0.clone(),
                format: domain::report::ReportFormat::Html,
                scope: ReportScopeDto::default(),
                data_source_id: None,
                analysis_receipts: Vec::new(),
            };
            let report_file = app_services::investigation::export_report_for_case(
                app_services::investigation::ReportExportContext {
                    connection: conn,
                    case: &active.meta,
                    case_root: &active.case_root,
                    request: &request,
                    cancel: &std::sync::atomic::AtomicBool::new(false),
                },
            )
            .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert!(output_dir.join(&report_file.file_name).exists());

            // Job tracking
            let job_id = JobRepo::new(conn).create(&case_id.0, "test_job")?;
            JobRepo::new(conn).update_progress(&job_id, 50, "halfway")?;
            JobRepo::new(conn).complete(&job_id, "done")?;

            Ok(())
        })
        .unwrap();
}
