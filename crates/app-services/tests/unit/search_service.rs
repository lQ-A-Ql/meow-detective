use super::*;
crate::native_source_test_support!();
use test_support::mark_source_projection_complete;

use chrono::Utc;
use domain::{
    file_catalog::FileSortDirection,
    file_search::{SearchEntryType, SearchFilesRequest, SearchSortKey},
};
use domain::{
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType, FileEntry,
    FileEntryId,
};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use search::SearchFileDocument;
use tempfile::TempDir;

fn setup_case(tmp: &TempDir, source_ids: &[&str]) -> persistence_sqlite::CaseWriteSession {
    std::fs::create_dir_all(tmp.path().join("artifacts/objects")).unwrap();
    let connection =
        persistence_sqlite::CaseWriteSession::open_or_create(&tmp.path().join("app.db")).unwrap();
    connection.run_migrations().unwrap();

    let case = domain::CaseMeta {
        id: CaseId("case-1".to_string()),
        name: "case".to_string(),
        number: None,
        examiner: None,
        notes: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    persistence_sqlite::repositories::case_repo::CaseRepo::new(&connection)
        .create(&case)
        .unwrap();
    for source_id in source_ids {
        let id = DataSourceId((*source_id).to_string());
        let source = DataSource {
            id: id.clone(),
            name: format!("source-{source_id}"),
            kind: DataSourceKind::LogicalDirectory,
            source_path: tmp.path().join(source_id),
            imported_at: Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage =
            persistence_source::control::source_storage(source_id, Some("linux"), None);
        storage.import_state = "ready".to_string();
        DataSourceRepo::new(&connection)
            .insert_with_storage(&CaseId("case-1".to_string()), &source, &storage)
            .unwrap();
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
            &connection,
        )
        .bind(
            "case-1",
            source_id,
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId((*source_id).into()),
                0,
                None,
            ),
            false,
        )
        .unwrap();
        persistence_source::control::open_source_db(tmp.path(), &id).unwrap();
    }
    connection
}

fn insert_entries(tmp: &TempDir, source_id: &str, documents: &[SearchFileDocument]) {
    let id = DataSourceId(source_id.to_string());
    let connection = persistence_source::control::open_source_db(tmp.path(), &id).unwrap();
    let entries = documents
        .iter()
        .map(|document| FileEntry {
            id: FileEntryId(document.file_id.clone()),
            parent_id: None,
            data_source_id: id.clone(),
            path: document.path.clone(),
            name: document.name.clone(),
            entry_type: if document.entry_type.eq_ignore_ascii_case("directory") {
                EntryType::Directory
            } else {
                EntryType::File
            },
            size: document.size,
            ext: (!document.extension.is_empty()).then(|| document.extension.clone()),
            deleted: document.deleted,
            hidden: document.hidden,
            system: document.system,
            encrypted: document.encrypted,
            read_only: false,
            archive: false,
            unix_mode: None,
            created_at: None,
            modified_at: document
                .modified_at
                .and_then(chrono::DateTime::<Utc>::from_timestamp_millis),
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        })
        .collect::<Vec<_>>();
    persistence_source::repositories::file_repo::FileRepo::new(&connection)
        .insert_batch(&entries)
        .unwrap();
    let store = persistence_source::runtime::open_store_for_write(&connection)
        .unwrap()
        .unwrap();
    persistence_source::store::replace_source_generation(
        &store,
        source_id,
        "search-fixture",
        &"a".repeat(64),
    )
    .unwrap();
    drop(store);
    mark_source_projection_complete(&connection, source_id);
    let index_dir = tmp.path().join("sources").join(source_id).join("index");
    let index = search::SearchIndex::create(&index_dir).unwrap();
    let mut writer = index.metadata_writer().unwrap();
    writer.add_documents(documents).unwrap();
    writer.commit().unwrap();
    let case = persistence_sqlite::CaseReadSession::open(&tmp.path().join("app.db")).unwrap();
    let (reference, _) =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case)
            .current("case-1", source_id)
            .unwrap();
    let scope = source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
        tmp.path(),
        &reference,
    )
    .unwrap();
    import_core::search_metadata_projection::publish_generation(
        &connection,
        &scope,
        &index_dir,
        &import_core::search_metadata_projection::input_revision(&connection).unwrap(),
        index.generation(),
        index.schema_version(),
    )
    .unwrap();
}

fn request(query: &str, limit: u32) -> SearchFilesRequest {
    SearchFilesRequest {
        query: query.to_string(),
        match_path: false,
        entry_type: SearchEntryType::Any,
        extensions: Vec::new(),
        data_source_ids: Vec::new(),
        sort_key: SearchSortKey::Name,
        sort_direction: FileSortDirection::Asc,
        offset: 0,
        limit,
        cursor: None,
    }
}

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

#[test]
fn file_search_indexes_directories_zero_byte_and_large_metadata_without_reading_content() {
    let tmp = TempDir::new().unwrap();
    let case_conn = setup_case(&tmp, &["ds-1"]);
    let mut large = document("large", "archive.7z", "/Downloads/archive.7z", "file");
    large.size = Some(3 * 1024 * 1024 * 1024);
    let documents = vec![
        document("empty", "report.txt", "/Downloads/report.txt", "file"),
        document("dir", "report-data", "/Downloads/report-data", "directory"),
        large,
    ];
    insert_entries(&tmp, "ds-1", &documents);

    let page = search_files_for_case(
        &case_conn,
        tmp.path(),
        &CaseId("case-1".to_string()),
        &request("report", 20),
    )
    .unwrap();

    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 2);
    assert!(page.items.iter().any(|item| item.name == "report.txt"));
    assert!(page.items.iter().any(|item| item.entry_type == "directory"));
    assert!(page.coverage.complete);
    assert_eq!(page.coverage.expected_entry_count, 3);
    assert_eq!(page.coverage.indexed_entry_count, 3);
}

#[test]
fn file_search_cursor_merges_sources_by_name_without_duplicates() {
    let tmp = TempDir::new().unwrap();
    let case_conn = setup_case(&tmp, &["ds-1", "ds-2"]);
    insert_entries(
        &tmp,
        "ds-1",
        &[
            document("one", "alpha.txt", "/alpha.txt", "file"),
            document("two", "charlie.txt", "/charlie.txt", "file"),
        ],
    );
    insert_entries(
        &tmp,
        "ds-2",
        &[
            document("one", "bravo.txt", "/bravo.txt", "file"),
            document("two", "delta.txt", "/delta.txt", "file"),
        ],
    );

    let mut current = request("", 2);
    let first = search_files_for_case_cursor(
        &case_conn,
        tmp.path(),
        &CaseId("case-1".to_string()),
        &current,
    )
    .unwrap();
    let mut names = first
        .items
        .iter()
        .map(|item| item.name.clone())
        .collect::<Vec<_>>();
    current.cursor = first.next_cursor;
    let second = search_files_for_case_cursor(
        &case_conn,
        tmp.path(),
        &CaseId("case-1".to_string()),
        &current,
    )
    .unwrap();
    names.extend(second.items.into_iter().map(|item| item.name));

    assert_eq!(
        names,
        vec!["alpha.txt", "bravo.txt", "charlie.txt", "delta.txt"]
    );
}

#[test]
fn file_search_cursor_keeps_descending_ties_stable_across_sources() {
    let tmp = TempDir::new().unwrap();
    let case_conn = setup_case(&tmp, &["ds-1", "ds-2"]);
    insert_entries(
        &tmp,
        "ds-1",
        &[
            document("zeta", "zeta.txt", "/zeta.txt", "file"),
            document("same", "same.txt", "/one/same.txt", "file"),
        ],
    );
    insert_entries(
        &tmp,
        "ds-2",
        &[
            document("same", "same.txt", "/two/same.txt", "file"),
            document("alpha", "alpha.txt", "/alpha.txt", "file"),
        ],
    );

    let mut current = request("", 1);
    current.sort_direction = FileSortDirection::Desc;
    let mut observed = Vec::new();
    loop {
        let page = search_files_for_case_cursor(
            &case_conn,
            tmp.path(),
            &CaseId("case-1".to_string()),
            &current,
        )
        .unwrap();
        observed.extend(
            page.items
                .into_iter()
                .map(|item| (item.name, item.data_source_id)),
        );
        let Some(cursor) = page.next_cursor else {
            break;
        };
        current.cursor = Some(cursor);
    }

    assert_eq!(
        observed,
        vec![
            ("zeta.txt".to_string(), "ds-1".to_string()),
            ("same.txt".to_string(), "ds-1".to_string()),
            ("same.txt".to_string(), "ds-2".to_string()),
            ("alpha.txt".to_string(), "ds-2".to_string()),
        ]
    );
}

#[test]
fn file_search_cursor_rejects_index_changes() {
    let tmp = TempDir::new().unwrap();
    let case_conn = setup_case(&tmp, &["ds-1"]);
    insert_entries(
        &tmp,
        "ds-1",
        &[
            document("one", "alpha.txt", "/alpha.txt", "file"),
            document("two", "bravo.txt", "/bravo.txt", "file"),
        ],
    );
    let mut first_request = request("", 1);
    let first = search_files_for_case_cursor(
        &case_conn,
        tmp.path(),
        &CaseId("case-1".to_string()),
        &first_request,
    )
    .unwrap();
    let cursor = first.next_cursor.unwrap();
    let index_dir = tmp.path().join("sources/ds-1/index");
    let index = search::SearchIndex::open(&index_dir).unwrap();
    let mut writer = index.metadata_writer().unwrap();
    writer
        .add_documents(&[document("three", "charlie.txt", "/charlie.txt", "file")])
        .unwrap();
    writer.commit().unwrap();
    first_request.cursor = Some(cursor);
    assert!(search_files_for_case_cursor(
        &case_conn,
        tmp.path(),
        &CaseId("case-1".to_string()),
        &first_request,
    )
    .is_err());
}
