use app_services::{case_service, search_service};
use transport::commands::{
    FileSortDirectionDto, SearchEntryTypeDto, SearchFilesRequest, SearchSortKeyDto,
};

#[test]
fn deep_search_offsets_require_a_cursor() {
    let root = tempfile::tempdir().unwrap();
    let active =
        case_service::create_case(&root.path().join("cases"), "search-test", Some("tester"))
            .unwrap();
    let connection = source_kernel::connection::open_existing_case_db(&active.db_path()).unwrap();
    let request = SearchFilesRequest {
        query: String::new(),
        match_path: false,
        entry_type: SearchEntryTypeDto::Any,
        extensions: Vec::new(),
        data_source_ids: Vec::new(),
        sort_key: SearchSortKeyDto::Name,
        sort_direction: FileSortDirectionDto::Asc,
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
