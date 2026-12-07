use transport::paging::{validate_page_offset, OffsetLimitError, MAX_PAGE_OFFSET};
use transport::proto::meow::{
    artifacts::v1::GetArtifactRowsRequest, timeline::v1::GetTimelineEventsRequest,
};

#[test]
fn item_offset_bounds_are_inclusive_and_report_typed_errors() {
    for offset in [0, 9_999, MAX_PAGE_OFFSET] {
        assert_eq!(validate_page_offset(offset), Ok(()));
    }
    for offset in [MAX_PAGE_OFFSET + 1, u64::MAX] {
        let error = validate_page_offset(offset).unwrap_err();
        assert_eq!(error, OffsetLimitError { offset });
        assert!(error.to_string().contains("nextCursor"));
        assert!(error.to_string().contains("10000"));
    }
}

#[test]
fn artifact_and_timeline_requests_share_item_offset_bounds() {
    for offset in [0, 9_999, 10_000, 10_001, u64::MAX] {
        let artifact = GetArtifactRowsRequest {
            offset,
            limit: Some(1),
            ..Default::default()
        };
        let timeline = GetTimelineEventsRequest {
            offset,
            limit: Some(1),
            ..Default::default()
        };
        let artifact_result = transport::artifacts::rows_request(artifact);
        let timeline_result = transport::timeline::rows_request(timeline);
        assert_eq!(artifact_result.is_ok(), offset <= MAX_PAGE_OFFSET);
        assert_eq!(timeline_result.is_ok(), artifact_result.is_ok());
    }
}

#[test]
fn item_cursors_require_zero_offset() {
    let cursor = transport::paging::encode_opaque_cursor(&serde_json::json!({"page":1})).unwrap();
    let artifact = GetArtifactRowsRequest {
        offset: 1,
        limit: Some(1),
        cursor: Some(cursor.clone()),
        ..Default::default()
    };
    let timeline = GetTimelineEventsRequest {
        offset: 1,
        limit: Some(1),
        cursor: Some(cursor),
        ..Default::default()
    };
    assert_eq!(
        transport::artifacts::rows_request(artifact)
            .unwrap_err()
            .message,
        "offset must be zero when cursor is provided"
    );
    assert_eq!(
        transport::timeline::rows_request(timeline)
            .unwrap_err()
            .message,
        "offset must be zero when cursor is provided"
    );
}
