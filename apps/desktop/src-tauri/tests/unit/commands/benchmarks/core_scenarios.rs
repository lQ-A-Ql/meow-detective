use super::{
    config::RunConfig,
    metrics::{measure, ScenarioCounters},
    native_fixture::NativeFixture,
    native_records::{seed_artifacts, seed_timeline, ARTIFACT_TYPE, TIMELINE_TYPE},
};
use domain::{
    file_catalog::FileSortDirection,
    file_search::{SearchEntryType, SearchFilesRequest, SearchSortKey},
};

pub(super) fn run(config: &RunConfig, scenario: &str) -> serde_json::Value {
    let fixture = NativeFixture::new(1, config.scale.core_files);
    if scenario == "artifact_list" {
        seed_artifacts(&fixture, 32, None);
    }
    if scenario == "timeline_filter" {
        seed_timeline(&fixture, 64);
    }
    let request = domain::report::ExportReportRequest {
        case_id: fixture.active.meta.id.0.clone(),
        format: domain::report::ReportFormat::Html,
        scope: domain::report::ReportScope::default(),
        data_source_id: None,
        analysis_receipts: Vec::new(),
    };
    let workload =
        serde_json::json!({"files": config.scale.core_files, "sources": 1, "requests": 1});
    fixture
        .active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            Ok(measure(config, scenario, workload, || {
                let rows = match scenario {
                    "search_query" => {
                        let request = SearchFilesRequest {
                            query: "item".into(),
                            match_path: false,
                            entry_type: SearchEntryType::File,
                            extensions: Vec::new(),
                            data_source_ids: Vec::new(),
                            sort_key: SearchSortKey::Name,
                            sort_direction: FileSortDirection::Asc,
                            offset: 0,
                            limit: 10,
                            cursor: None,
                        };
                        let page = app_services::search::search_files_for_case_cursor(
                            connection,
                            &fixture.active.case_root,
                            &fixture.active.meta.id,
                            &request,
                        )
                        .unwrap();
                        assert_eq!(page.total, config.scale.core_files as u64);
                        assert!(page.items.iter().all(|item| item.name.starts_with("item-")));
                        page.items.len()
                    }
                    "file_tree_expand" => evidence_access::file_service::get_file_tree_for_case(
                        connection,
                        &fixture.active.case_root,
                        &fixture.active.meta.id,
                        false,
                    )
                    .unwrap()
                    .len(),
                    "file_paginate" => {
                        evidence_access::file_service::list_file_entries_page_for_case(
                            connection,
                            &fixture.active.case_root,
                            &fixture.active.meta.id,
                            &fixture.sources[0],
                            None,
                            0,
                            10,
                        )
                        .unwrap()
                        .rows
                        .len()
                    }
                    "timeline_filter" => {
                        let page = app_services::analysis::query_timeline_filtered_for_case(
                            connection,
                            &fixture.active.case_root,
                            &fixture.active.meta.id,
                            app_services::analysis::TimelineQuery {
                                batch_id: None,
                                offset: 0,
                                limit: 20,
                                time_start: None,
                                time_end: None,
                                event_type: Some(TIMELINE_TYPE),
                                cursor: None,
                            },
                        )
                        .unwrap();
                        assert_eq!(page.total, 64);
                        page.items.len()
                    }
                    "artifact_list" => {
                        let page =
                            app_services::analysis::get_artifact_rows_page_with_cursor_for_case(
                                connection,
                                &fixture.active.case_root,
                                &fixture.active.meta.id,
                                Some(ARTIFACT_TYPE),
                                0,
                                20,
                                None,
                            )
                            .unwrap();
                        assert_eq!(page.total, 32);
                        page.items.len()
                    }
                    "report_export" => {
                        let report = app_services::investigation::export_report_for_case(
                            app_services::investigation::ReportExportContext {
                                connection: &mut *connection,
                                case: &fixture.active.meta,
                                case_root: &fixture.active.case_root,
                                request: &request,
                                cancel: &std::sync::atomic::AtomicBool::new(false),
                            },
                        )
                        .unwrap();
                        assert!(
                            std::fs::metadata(
                                fixture
                                    .active
                                    .case_root
                                    .join("reports")
                                    .join(report.file_name)
                            )
                            .unwrap()
                            .len()
                                > 0
                        );
                        1
                    }
                    _ => unreachable!(),
                };
                assert!(rows > 0, "benchmark {scenario} produced no results");
                ScenarioCounters {
                    returned_rows: Some(rows as u64),
                    ..Default::default()
                }
            }))
        })
        .unwrap()
}
