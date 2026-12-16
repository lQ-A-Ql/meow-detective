use app_services::cases as case_service;
use app_services::search as search_service;
use domain::{
    file_catalog::FileSortDirection,
    file_search::{SearchEntryType, SearchFilesRequest, SearchSortKey},
};

#[test]
fn deep_search_offsets_require_a_cursor() {
    let root = tempfile::tempdir().unwrap();
    let active =
        case_service::create_case(&root.path().join("cases"), "search-test", Some("tester"))
            .unwrap();
    let connection =
        persistence_sqlite::CaseWriteSession::open_existing(&active.db_path()).unwrap();
    let request = SearchFilesRequest {
        query: String::new(),
        match_path: false,
        entry_type: SearchEntryType::Any,
        extensions: Vec::new(),
        data_source_ids: Vec::new(),
        sort_key: SearchSortKey::Name,
        sort_direction: FileSortDirection::Asc,
        offset: 100_001,
        limit: 50,
        cursor: None,
    };
    let error = search_service::search_files_for_case(
        &connection,
        &active.case_root,
        &active.meta.id,
        &request,
    )
    .unwrap_err();
    assert!(error.to_string().contains("nextCursor"));
}
