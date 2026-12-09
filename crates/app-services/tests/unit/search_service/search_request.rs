use super::*;
crate::native_source_test_support!();
use crate::search_service::record_search_step;
use test_support::mark_source_projection_complete;

use chrono::Utc;
use domain::{
    file_catalog::FileSortDirection,
    file_search::{SearchEntryType, SearchSortKey},
};
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::datasource_repo::{DataSourceRepo, DataSourceStorage};
use search::SearchFileDocument;
use tempfile::TempDir;

fn document(id: &str, name: &str, path: &str, entry_type: &str) -> SearchFileDocument {
    SearchFileDocument {
        file_id: id.to_string(),
        path: path.to_string(),
        name: name.to_string(),
        extension: name
            .rsplit_once('.')
            .map(|(_, ext)| ext)
            .unwrap_or_default()
            .to_string(),
        entry_type: entry_type.to_string(),
        size: Some(0),
        modified_at: None,
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
    }
}

fn request(query: &str, offset: u64, limit: u32) -> SearchFilesRequest {
    SearchFilesRequest {
        query: query.to_string(),
        match_path: false,
        entry_type: SearchEntryType::Any,
        extensions: Vec::new(),
        data_source_ids: Vec::new(),
        sort_key: SearchSortKey::Name,
        sort_direction: FileSortDirection::Asc,
        offset,
        limit,
        cursor: None,
    }
}

struct SearchRequestFixture {
    case_root: std::path::PathBuf,
    case_id: domain::CaseId,
    case_conn: rusqlite::Connection,
}

fn setup_indexed_case(tmp: &TempDir) -> SearchRequestFixture {
    std::fs::create_dir_all(tmp.path().join("artifacts/objects")).unwrap();
    let active =
        crate::case_service::create_case(&tmp.path().join("cases"), "search-request", None)
            .expect("create case");
    let case_root = active.case_root.clone();
    let case_id = active.meta.id.clone();
    let case_conn = source_kernel::connection::open_case_db(&case_root.join("app.db"))
        .expect("open case database");

    let source_id = DataSourceId("ds-1".to_string());
    let source = DataSource {
        id: source_id.clone(),
        name: "source-ds-1".to_string(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: tmp.path().join("ds-1"),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = DataSourceStorage::source_db("ds-1", Some("linux"), None);
    storage.import_state = "ready".to_string();
    DataSourceRepo::new(&case_conn)
        .insert_with_storage(&case_id, &source, &storage)
        .expect("register data source");
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case_conn)
            .bind(
                &case_id.0,
                &source_id.0,
                &domain::structure::SourceRevisionContent::observed(
                    domain::structure::AcquisitionId(source_id.0.clone()),
                    0,
                    None,
                ),
                false,
            )
            .unwrap();

    let source_conn =
        persistence_source::control::open_source_db(&case_root, &source_id).expect("open source");
    let documents = vec![
        document("one", "report.txt", "/Downloads/report.txt", "file"),
        document("two", "report-data", "/Downloads/report-data", "directory"),
    ];
    FileRepo::new(&source_conn)
        .insert_batch(
            &documents
                .iter()
                .map(|entry| domain::FileEntry {
                    id: domain::FileEntryId(entry.file_id.clone()),
                    parent_id: None,
                    data_source_id: source_id.clone(),
                    path: entry.path.clone(),
                    name: entry.name.clone(),
                    entry_type: if entry.entry_type.eq_ignore_ascii_case("directory") {
                        domain::EntryType::Directory
                    } else {
                        domain::EntryType::File
                    },
                    size: entry.size,
                    ext: (!entry.extension.is_empty()).then_some(entry.extension.clone()),
                    deleted: entry.deleted,
                    hidden: entry.hidden,
                    system: entry.system,
                    encrypted: entry.encrypted,
                    read_only: false,
                    archive: false,
                    unix_mode: None,
                    created_at: None,
                    modified_at: None,
                    accessed_at: None,
                    changed_at: None,
                    hash_sha256: None,
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
    let store = persistence_source::runtime::open_store_for_write(&source_conn)
        .unwrap()
        .unwrap();
    persistence_source::fjall::replace_source_generation(
        &store,
        "ds-1",
        "search-request-fixture",
        &"a".repeat(64),
    )
    .unwrap();
    drop(store);
    mark_source_projection_complete(&source_conn, "ds-1");
    let index_dir = case_root.join("sources").join("ds-1").join("index");
    let index = search::SearchIndex::create(&index_dir).unwrap();
    let mut writer = index.metadata_writer().unwrap();
    writer.add_documents(&documents).unwrap();
    writer.commit().unwrap();
    let scope = source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
        &case_root, &reference,
    )
    .unwrap();
    import_core::search_metadata_projection::publish_generation(
        &source_conn,
        &scope,
        &index_dir,
        &import_core::search_metadata_projection::input_revision(&source_conn).unwrap(),
        index.generation(),
        index.schema_version(),
    )
    .unwrap();

    SearchRequestFixture {
        case_root,
        case_id,
        case_conn,
    }
}

fn recorded_search_params(case_root: &std::path::Path) -> Vec<String> {
    let conn =
        source_kernel::connection::open_case_db(&case_root.join("app.db")).expect("open case db");
    let mut statement = conn
        .prepare("SELECT params_json FROM investigation_steps WHERE step_kind = 'search'")
        .expect("prepare investigation step query");
    statement
        .query_map([], |row| row.get(0))
        .expect("query investigation steps")
        .collect::<Result<Vec<String>, _>>()
        .expect("read investigation step params")
}

#[test]
fn search_request_reports_performance_and_records_step_for_first_page() {
    let tmp = TempDir::new().unwrap();
    let fixture = setup_indexed_case(&tmp);
    let mut reported = 0u32;

    let page = search_files_request_for_case(
        &fixture.case_conn,
        &fixture.case_root,
        &fixture.case_id,
        &request("report", 0, 20),
        |report| {
            reported += 1;
            assert!(report
                .metrics
                .iter()
                .any(|metric| metric.key == "search.query.rows"));
        },
    )
    .expect("first-page search succeeds");

    assert_eq!(page.total, 2);
    assert_eq!(reported, 1);
    record_search_step(
        &fixture.case_root,
        &fixture.case_id,
        &request("report", 0, 20),
        page.total,
        page.took_ms as u32,
    );

    let params = recorded_search_params(&fixture.case_root);
    assert_eq!(params.len(), 1);
    let params: serde_json::Value = serde_json::from_str(&params[0]).expect("parse step params");
    assert_eq!(params["query"], "report");
    assert_eq!(params["offset"], 0);
    assert_eq!(params["limit"], 20);
    assert_eq!(params["cursorContinuation"], false);
    assert_eq!(params["totalHits"], 2);
}

#[test]
fn search_request_uses_offset_path_for_later_pages() {
    let tmp = TempDir::new().unwrap();
    let fixture = setup_indexed_case(&tmp);
    let mut reported = 0u32;

    let page = search_files_request_for_case(
        &fixture.case_conn,
        &fixture.case_root,
        &fixture.case_id,
        &request("report", 1, 20),
        |_report| reported += 1,
    )
    .expect("offset search succeeds");

    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 1);
    assert_eq!(reported, 1);
    record_search_step(
        &fixture.case_root,
        &fixture.case_id,
        &request("report", 1, 20),
        page.total,
        page.took_ms as u32,
    );

    let params = recorded_search_params(&fixture.case_root);
    assert_eq!(params.len(), 1);
    let params: serde_json::Value = serde_json::from_str(&params[0]).expect("parse step params");
    assert_eq!(params["offset"], 1);
    assert_eq!(params["cursorContinuation"], false);
    assert_eq!(params["totalHits"], 2);
}

#[test]
fn search_result_survives_a_best_effort_audit_open_failure() {
    let tmp = TempDir::new().unwrap();
    let fixture = setup_indexed_case(&tmp);
    let page = search_files_request_for_case(
        &fixture.case_conn,
        &fixture.case_root,
        &fixture.case_id,
        &request("report", 0, 20),
        |_report| {},
    )
    .expect("search must complete before the optional audit runs");
    let missing_case_root = tmp.path().join("missing-audit-case");

    record_search_step(
        &missing_case_root,
        &fixture.case_id,
        &request("report", 0, 20),
        page.total,
        page.took_ms as u32,
    );

    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 2);
    assert!(!missing_case_root.join("app.db").exists());
}
