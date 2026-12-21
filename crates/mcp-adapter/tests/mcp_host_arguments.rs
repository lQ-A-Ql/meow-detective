use analysis_core::analysis_service::AnalysisSourceReadRuntime;
use app_services::cases as case_service;
use mcp_adapter::{
    execute_analysis_tool, execute_tool, McpHostAnalysisQueryContext, McpHostQueryContext,
};
use persistence_sqlite::CaseReadAccess;
use serde_json::json;

#[test]
fn generated_and_dynamic_query_boundaries_reject_unknown_fields_before_source_lookup() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/mcp-argument-tests");
    std::fs::create_dir_all(&root).unwrap();
    let workspace = tempfile::tempdir_in(root).unwrap();
    let case = case_service::create_case(workspace.path(), "MCP fields", None).unwrap();
    let connection = case.write_session().unwrap();
    let query = || {
        McpHostQueryContext::new(
            &app_services::cases::CaseOperations,
            connection.read(),
            &case.case_root,
            &case.meta,
        )
        .unwrap()
    };
    for (name, arguments) in [
        (
            "forensics.get_current_case",
            json!({"unexpectedEvidenceField":true}),
        ),
        (
            "forensics.get_data_source",
            json!({"dataSourceId":"missing-source","unexpectedEvidenceField":true}),
        ),
        (
            "forensics.get_timeline_events",
            json!({"limit":1,"unexpectedEvidenceField":true}),
        ),
        (
            "forensics.get_timeline_facets",
            json!({"bucketCount":20,"unexpectedEvidenceField":true}),
        ),
        (
            "forensics.search_files",
            json!({"query":"","unexpectedEvidenceField":true}),
        ),
    ] {
        let error = execute_tool(query(), name, &arguments).unwrap_err();
        assert!(
            error.to_string().contains("unexpectedEvidenceField"),
            "{name}: {error}"
        );
    }
    let runtime = AnalysisSourceReadRuntime::default();
    for (name, arguments) in [
        (
            "forensics.get_correlation_snapshot",
            json!({"limit":1,"unexpectedEvidenceField":true}),
        ),
        (
            "forensics.query_graph",
            json!({"startIds":[],"unexpectedEvidenceField":true}),
        ),
        (
            "forensics.get_provenance_chain",
            json!({"edgeId":"edge","unexpectedEvidenceField":true}),
        ),
        (
            "forensics.get_file_classification_board",
            json!({"dataSourceId":"missing-source","unexpectedEvidenceField":true}),
        ),
        (
            "forensics.get_analysis_system_info",
            json!({"dataSourceId":"missing-source","unexpectedEvidenceField":true}),
        ),
    ] {
        let error = execute_analysis_tool(
            McpHostAnalysisQueryContext {
                query: query(),
                runtime: &runtime,
            },
            name,
            &arguments,
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("unexpectedEvidenceField"),
            "{name}: {error}"
        );
    }
}

#[test]
fn timeline_queries_bind_the_active_case_and_preserve_the_offset_limit() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/mcp-timeline-tests");
    std::fs::create_dir_all(&root).unwrap();
    let workspace = tempfile::tempdir_in(root).unwrap();
    let case = case_service::create_case(workspace.path(), "MCP timeline", None).unwrap();
    let connection = case.write_session().unwrap();
    let query = || {
        McpHostQueryContext::new(
            &app_services::cases::CaseOperations,
            connection.read(),
            &case.case_root,
            &case.meta,
        )
        .unwrap()
    };
    let value = execute_tool(
        query(),
        "forensics.get_timeline_events",
        &json!({"offset":infrastructure::paging::MAX_PAGE_OFFSET.to_string(),"limit":1}),
    )
    .unwrap();
    let page: transport::proto::meow::timeline::v1::TimelinePage =
        transport::proto_json::from_value("meow.timeline.v1.TimelinePage", value).unwrap();
    assert_eq!(page.total, 0);
    assert!(page.items.is_empty());
    let error = execute_tool(
        query(),
        "forensics.get_timeline_events",
        &json!({"offset":infrastructure::paging::MAX_PAGE_OFFSET + 1,"limit":1}),
    )
    .unwrap_err();
    let error = transport::CommandError::from_typed_service_error(error);
    assert_eq!(
        error.category,
        domain::error::ErrorCategory::Validation.as_str()
    );
    assert!(error.message.contains("nextCursor"));
    for (tool, arguments) in [
        (
            "forensics.get_timeline_events",
            json!({"limit":null,"offset":"0"}),
        ),
        ("forensics.get_timeline_facets", json!({"bucketCount":null})),
    ] {
        assert!(execute_tool(query(), tool, &arguments).is_ok(), "{tool}");
    }
    for tool in [
        "forensics.get_timeline_events",
        "forensics.get_timeline_facets",
    ] {
        for arguments in [
            json!({"caseId":"another-case"}),
            json!({"case_id":"another-case"}),
        ] {
            let error = execute_tool(query(), tool, &arguments).unwrap_err();
            assert!(
                error.to_string().contains("active MCP session"),
                "{tool}: {error}"
            );
        }
    }
}
