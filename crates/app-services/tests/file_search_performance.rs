#[path = "support/file_search_case.rs"]
mod fixture;
#[path = "support/fjall_projection.rs"]
mod fjall_projection;

use app_services::search::clear_source_file_search_cache;
use app_services::search::search_files_for_case;
use app_services::search::search_files_for_case_cursor;
use app_services::search::SearchError;
use domain::{
    file_catalog::FileSortDirection,
    file_search::{SearchEntryType, SearchFileResultPage, SearchFilesRequest, SearchSortKey},
};
use fixture::{document, SearchCase};
use persistence_source::instrumentation::ProcessMeasurement;
use persistence_source::instrumentation::StorageCounters;

fn request(limit: u32) -> SearchFilesRequest {
    SearchFilesRequest {
        query: String::new(),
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

fn page(
    case: &SearchCase,
    request: &SearchFilesRequest,
) -> Result<SearchFileResultPage, SearchError> {
    let connection = case.active.write_session().unwrap();
    search_files_for_case_cursor(
        &*connection,
        &case.active.case_root,
        &case.active.meta.id,
        request,
    )
}

fn measured_page(
    case: &SearchCase,
    request: &SearchFilesRequest,
) -> (SearchFileResultPage, StorageCounters) {
    let measurement = ProcessMeasurement::start().unwrap();
    let result = page(case, request).unwrap();
    let counters = measurement.snapshot();
    (result, counters)
}

#[test]
fn real_source_indexes_reuse_sessions_merge_pages_and_expire_generations() {
    let case = SearchCase::new();
    let documents = (0..5).map(document).collect::<Vec<_>>();
    for source in 0..64 {
        case.add_source(&format!("s{source:02}"), &documents);
    }
    let mut current = request(50);
    let (first, cold) = measured_page(&case, &current);
    assert_eq!(cold.search_index_opens, 64);
    assert_eq!(cold.query_session_opens, 64);
    assert_eq!(cold.search_input_resolutions, 64);
    assert_eq!(cold.search_input_validations, 128);
    assert!(cold.ranked_hits <= 64 * 50);
    assert!(cold.merge_comparisons > 0 && cold.merge_comparisons < 2_000);
    assert!(first.coverage.complete);
    let original_cursor = first.next_cursor.clone().unwrap();
    let scoped = |item: &domain::file_search::SearchFileHit| {
        format!(
            "ds:{}:{}",
            item.data_source_id,
            item.evidence_ref.local_id().unwrap()
        )
    };
    let mut actual = first.items.iter().map(scoped).collect::<Vec<_>>();
    current.cursor = Some(original_cursor.clone());
    let (second, hot) = measured_page(&case, &current);
    assert_eq!(hot.search_index_opens, 0);
    assert_eq!(hot.query_session_opens, 0);
    assert_eq!(hot.search_input_resolutions, 64);
    assert_eq!(hot.search_input_validations, 128);
    assert!(hot.ranked_hits <= 64 * 50);
    actual.extend(second.items.iter().map(scoped));
    current.cursor = second.next_cursor;
    while current.cursor.is_some() {
        let result = page(&case, &current).unwrap();
        actual.extend(result.items.iter().map(scoped));
        current.cursor = result.next_cursor;
    }
    let expected = (0..5)
        .flat_map(|file| (0..64).map(move |source| format!("ds:s{source:02}:f{file}")))
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
    let mut offset = request(31);
    offset.offset = 137;
    let connection = case.active.write_session().unwrap();
    let result = search_files_for_case(
        &*connection,
        &case.active.case_root,
        &case.active.meta.id,
        &offset,
    )
    .unwrap();
    drop(connection);
    assert_eq!(
        result.items.iter().map(scoped).collect::<Vec<_>>(),
        expected[137..168]
    );

    clear_source_file_search_cache(&case.active.case_root, "s00").unwrap();
    let mut single = request(1);
    single.data_source_ids = vec!["s00".to_owned()];
    let (before, reopened) = measured_page(&case, &single);
    assert_eq!(reopened.search_index_opens, 1);
    assert_eq!(reopened.query_session_opens, 1);
    single.cursor = before.next_cursor;
    case.add_documents("s00", &[document(5)]);
    let refresh_measurement = ProcessMeasurement::start().unwrap();
    let stale_result = page(&case, &single);
    let refresh = refresh_measurement.snapshot();
    drop(refresh_measurement);
    assert!(matches!(stale_result, Err(SearchError::InvalidInput(_))));
    assert_eq!(refresh.search_index_opens, 0);
    assert_eq!(refresh.query_session_opens, 1);
    single.cursor = None;
    let (updated, changed) = measured_page(&case, &single);
    assert_eq!(updated.total, 6);
    assert_eq!(changed.search_index_opens, 0);
    assert_eq!(changed.query_session_opens, 0);
    single.cursor = updated.next_cursor;
    clear_source_file_search_cache(&case.active.case_root, "s00").unwrap();
    std::fs::remove_dir_all(case.index_path("s00")).unwrap();
    case.add_documents("s00", &(0..6).map(document).collect::<Vec<_>>());
    assert!(matches!(
        page(&case, &single),
        Err(SearchError::InvalidInput(_))
    ));

    case.add_source("s64", &documents);
    let (many, _) = measured_page(&case, &request(1));
    assert_eq!(many.coverage.ready_source_count, 65);
    let mut touch = request(1);
    for source in 0..65 {
        touch.data_source_ids = vec![format!("s{source:02}")];
        let touched = page(&case, &touch).unwrap();
        assert_eq!(touched.coverage.ready_source_count, 1);
        assert_eq!(touched.total, if source == 0 { 6 } else { 5 });
    }
    single.cursor = None;
    let (_, evicted) = measured_page(&case, &single);
    assert_eq!(evicted.search_index_opens, 1);
    assert_eq!(evicted.query_session_opens, 1);
    let mut oversized = single.clone();
    oversized.query = "a".repeat(8 * 1024 * 1024);
    assert!(matches!(
        page(&case, &oversized),
        Err(SearchError::Resources(_))
    ));
    let mut connection = case.active.write_session().unwrap();
    app_services::cases::delete_data_source_in(&mut connection, &case.active.case_root, "s64")
        .unwrap();
    drop(connection);
    let mut stale = request(1);
    stale.cursor = many.next_cursor;
    assert!(matches!(
        page(&case, &stale),
        Err(SearchError::InvalidInput(_))
    ));
}

#[test]
fn published_input_resolution_and_validation_are_constant_per_source_and_page() {
    let case = SearchCase::new();
    let documents = (0..256).map(document).collect::<Vec<_>>();
    for source in ["a", "b"] {
        case.add_source(source, &documents);
    }
    page(&case, &request(1)).unwrap();
    let (small, small_work) = measured_page(&case, &request(1));
    let (large, large_work) = measured_page(&case, &request(500));
    assert_eq!(small.items.len(), 1);
    assert_eq!(large.items.len(), 500);
    for work in [small_work, large_work] {
        assert_eq!(work.search_input_resolutions, 2);
        assert_eq!(work.search_input_validations, 4);
        assert_eq!(work.search_index_opens, 0);
        assert_eq!(work.query_session_opens, 0);
    }
    assert_eq!(small_work.point_reads, large_work.point_reads);
    assert_eq!(small_work.scan_calls, large_work.scan_calls);
    assert_eq!(small_work.scan_entries, large_work.scan_entries);
}
