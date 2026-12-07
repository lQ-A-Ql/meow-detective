use super::*;

#[test]
fn timeline_mcp_uses_protobuf_json_and_enforces_the_item_offset_limit() {
    let workspace = tempfile::tempdir().unwrap();
    let case =
        app_services::case_service::create_case(workspace.path(), "timeline-mcp", None).unwrap();
    let connection = case.connection().unwrap();
    let context = McpHostQueryContext {
        connection: &connection,
        case_root: &case.case_root,
        case_meta: &case.meta,
    };
    let value = execute(
        &context,
        "forensics.get_timeline_events",
        &serde_json::json!({"caseId":case.meta.id.0,"offset":transport::paging::MAX_PAGE_OFFSET.to_string(),"limit":1}),
    )
    .unwrap();
    let page: wire::TimelinePage =
        transport::proto_json::from_value("meow.timeline.v1.TimelinePage", value).unwrap();
    assert_eq!(page.total, 0);
    assert!(page.items.is_empty());
    let error = execute(
        &context,
        "forensics.get_timeline_events",
        &serde_json::json!({"caseId":case.meta.id.0,"offset":transport::paging::MAX_PAGE_OFFSET + 1,"limit":1}),
    )
    .unwrap_err();
    let error = transport::CommandError::from_typed_service_error(error);
    assert_eq!(
        error.category,
        transport::ErrorCategory::Validation.as_str()
    );
    assert!(error.message.contains("nextCursor"));
}
