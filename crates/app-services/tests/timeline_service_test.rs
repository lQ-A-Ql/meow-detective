//! Integration tests for timeline_service.

use app_services::{case_service, timeline_service};
use evidence_access::file_service;
use evidence_core::LogicalFsReader;
use tempfile::TempDir;
#[path = "support/source_generation.rs"]
mod source_generation;

fn open_source_connection(
    active: &source_kernel::active_case::ActiveCase,
    data_source: &domain::DataSource,
) -> Result<persistence_source::SourceWriteSession, persistence_sqlite::DbError> {
    let connection =
        persistence_source::SourceWriteSession::open_or_create(&active.case_root, &data_source.id)?;
    persistence_source::repositories::datasource_repo::DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(&active.meta.id, data_source)?;
    Ok(connection)
}

fn setup_test_case() -> (TempDir, source_kernel::active_case::ActiveCase) {
    let tmp = TempDir::new().unwrap();
    let cases_dir = tmp.path().join("cases");
    let active = case_service::create_case(&cases_dir, "timeline-test", Some("tester")).unwrap();
    (tmp, active)
}

fn create_test_files(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("file1.txt"), b"content1").unwrap();
    std::fs::write(dir.join("file2.txt"), b"content2").unwrap();
    std::fs::write(dir.join("file3.log"), b"log content").unwrap();
}

fn project_catalog(
    connection: &mut persistence_source::SourceWriteSession,
    source: &domain::DataSourceId,
) -> Result<u64, timeline_service::TimelineProjectionError> {
    source_generation::seal(connection, source);
    timeline_service::materialize_file_activity_unknown(connection)
        .map(|projection| projection.inserted_count)
}

#[test]
fn project_and_query_timeline() {
    let (tmp, active) = setup_test_case();
    let evidence_dir = tmp.path().join("evidence");
    create_test_files(&evidence_dir);

    active
        .with_write(|conn| {
            let ds_id = domain::DataSourceId(uuid::Uuid::new_v4().to_string());

            // Insert data source
            let data_source = domain::DataSource {
                id: ds_id.clone(),
                name: "test-evidence".into(),
                kind: domain::DataSourceKind::LogicalDirectory,
                source_path: evidence_dir.clone(),
                imported_at: chrono::Utc::now(),
                provenance: domain::DataSourceProvenance::unknown(),
            };
            persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(conn)
                .insert_with_storage(
                    &active.meta.id,
                    &data_source,
                    &persistence_source::control::source_storage(&data_source.id.0, None, None),
                )?;
            let mut source_conn = open_source_connection(&active, &data_source)?;

            // Enumerate files
            let fs = LogicalFsReader::open(&evidence_dir, "test-evidence")
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            let stats = file_service::enumerate_filesystem(&source_conn, &ds_id, &fs)?;
            assert!(stats.file_count > 0, "Expected files");

            // Project timeline
            let tl_count = project_catalog(&mut source_conn, &ds_id)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert!(tl_count > 0, "Expected timeline events");

            // Query timeline
            let result = timeline_service::query_timeline(&source_conn, 0, 100)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert!(result.total > 0, "Expected total > 0");
            assert!(!result.items.is_empty(), "Expected items");

            // Verify event structure
            let first = &result.items[0];
            assert!(!first.id.is_empty(), "Expected non-empty id");
            assert!(!first.ts.is_empty(), "Expected non-empty timestamp");
            assert!(
                first.event_type.starts_with("FILE_"),
                "Expected FILE_ event type"
            );

            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn timeline_pagination() {
    let (tmp, active) = setup_test_case();
    let evidence_dir = tmp.path().join("evidence");
    create_test_files(&evidence_dir);

    active
        .with_write(|conn| {
            let ds_id = domain::DataSourceId(uuid::Uuid::new_v4().to_string());

            let data_source = domain::DataSource {
                id: ds_id.clone(),
                name: "test-evidence".into(),
                kind: domain::DataSourceKind::LogicalDirectory,
                source_path: evidence_dir.clone(),
                imported_at: chrono::Utc::now(),
                provenance: domain::DataSourceProvenance::unknown(),
            };
            persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(conn)
                .insert_with_storage(
                    &active.meta.id,
                    &data_source,
                    &persistence_source::control::source_storage(&data_source.id.0, None, None),
                )?;
            let mut source_conn = open_source_connection(&active, &data_source)?;

            let fs = LogicalFsReader::open(&evidence_dir, "test-evidence")
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            file_service::enumerate_filesystem(&source_conn, &ds_id, &fs)?;

            let tl_count = project_catalog(&mut source_conn, &ds_id)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;

            // Query with limit
            let result1 = timeline_service::query_timeline(&source_conn, 0, 2)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert_eq!(result1.items.len(), 2.min(tl_count as usize));
            assert_eq!(result1.total, tl_count);

            // Query with offset
            let result2 = timeline_service::query_timeline(&source_conn, 2, 100)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert_eq!(result2.total, tl_count);
            // Items may be empty if total <= 2

            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn timeline_filtered_by_event_type() {
    let (tmp, active) = setup_test_case();
    let evidence_dir = tmp.path().join("evidence");
    create_test_files(&evidence_dir);

    active
        .with_write(|conn| {
            let ds_id = domain::DataSourceId(uuid::Uuid::new_v4().to_string());

            let data_source = domain::DataSource {
                id: ds_id.clone(),
                name: "test-evidence".into(),
                kind: domain::DataSourceKind::LogicalDirectory,
                source_path: evidence_dir.clone(),
                imported_at: chrono::Utc::now(),
                provenance: domain::DataSourceProvenance::unknown(),
            };
            persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(conn)
                .insert_with_storage(
                    &active.meta.id,
                    &data_source,
                    &persistence_source::control::source_storage(&data_source.id.0, None, None),
                )?;
            let mut source_conn = open_source_connection(&active, &data_source)?;

            let fs = LogicalFsReader::open(&evidence_dir, "test-evidence")
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            file_service::enumerate_filesystem(&source_conn, &ds_id, &fs)?;

            project_catalog(&mut source_conn, &ds_id)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;

            // Query all events
            let all = timeline_service::query_timeline(&source_conn, 0, 1000)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;

            // Query filtered by FILE_CREATED
            let filtered = timeline_service::query_timeline_filtered(
                &source_conn,
                0,
                1000,
                None,
                None,
                Some("FILE_CREATED"),
            )
            .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;

            // Should have fewer or equal events
            assert!(
                filtered.total <= all.total,
                "Filtered total should be <= all total"
            );

            // All filtered events should be FILE_CREATED
            for event in &filtered.items {
                assert_eq!(event.event_type, "FILE_CREATED");
            }

            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}
