use serde_json::json;
use transport::commands::{
    ClassifyFilesRequest, ExportDeletedRecoveryRequest, GetEvtxEventSummaryRequest,
    ListDeletedRecoveriesRequest, ReadDeletedRecoveryRangeRequest, RunDeletedRecoveryRequest,
    SearchDeletedRecoveriesByHashRequest,
};
use transport::dto::EvtxEventViewDto;
use transport::proto::meow::evidence::v1 as wire;
use transport::proto::meow::{
    artifacts::v1::{GetArtifactByIdRequest, GetArtifactRowsRequest},
    timeline::{
        facets::v1::GetTimelineFacetsRequest,
        projection::v1::RebuildTimelineProjectionRequest,
        v1::{GetTimelineEventByIdRequest, GetTimelineEventsRequest},
    },
};
use transport::proto_json::from_value;

fn file_reference() -> wire::EvidenceRef {
    transport::evidence_reference::to_proto(
        &domain::evidence_lineage::EvidenceRef::file(
            domain::evidence_lineage::GenerationRef::new(
                domain::structure::SourceRevisionRef {
                    case_id: "case".into(),
                    source_id: "source".into(),
                    revision: 1,
                },
                "catalog",
            )
            .unwrap(),
            domain::FileEntryId("file-1".into()),
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn classify_files_request_deserializes_sample_size() {
    let request: ClassifyFilesRequest =
        serde_json::from_str(r#"{"dataSourceId":"ds-1","sampleSize":1000}"#)
            .expect("classification request must deserialize");

    assert_eq!(request.data_source_id, "ds-1");
    assert_eq!(request.sample_size, Some(1000));
}

#[test]
fn evtx_summary_request_deserializes_view_and_bounds_page_size() {
    let mut request: GetEvtxEventSummaryRequest = serde_json::from_str(
        r#"{"dataSourceId":"ds-1","view":"process","offset":500,"limit":999999}"#,
    )
    .unwrap();

    request.validate().unwrap();
    assert_eq!(request.view, Some(EvtxEventViewDto::Process));
    assert_eq!(request.offset, 500);
    assert_eq!(request.limit, 500);
}

#[test]
fn extract_file_request_rejects_device_destination() {
    let request = wire::ExtractFileRequest {
        operation_id: "extract-operation-1".to_string(),
        file_ref: Some(file_reference()),
        destination_path: r"\\.\PhysicalDrive0".to_string(),
        overwrite: false,
    };

    assert!(transport::catalog::extraction_request(request).is_err());
}

#[test]
fn extract_file_request_rejects_invalid_operation_id() {
    let request = wire::ExtractFileRequest {
        operation_id: "invalid operation id".to_string(),
        file_ref: Some(file_reference()),
        destination_path: r"C:\exports\file.bin".to_string(),
        overwrite: false,
    };

    assert!(transport::catalog::extraction_request(request).is_err());
}

#[test]
fn timeline_request_rejects_excessive_limit() {
    let request = GetTimelineEventsRequest {
        limit: Some(u32::MAX),
        ..Default::default()
    };

    assert!(transport::timeline::rows_request(request).is_err());
}

#[test]
fn timeline_request_rejects_reversed_time_range() {
    let request = GetTimelineEventsRequest {
        time_start: Some("2026-02-02T00:00:00Z".to_string()),
        time_end: Some("2026-01-01T00:00:00Z".to_string()),
        ..Default::default()
    };

    assert!(transport::timeline::rows_request(request).is_err());
}

#[test]
fn timeline_requests_normalize_rfc3339_boundaries_and_bound_facets() {
    let request = GetTimelineEventsRequest {
        time_start: Some("2026-02-02T08:00:00+08:00".to_string()),
        time_end: Some("2026-02-02T01:00:00Z".to_string()),
        ..Default::default()
    };
    let request = transport::timeline::rows_request(request).unwrap();
    assert_eq!(
        request.time_start.as_deref(),
        Some("2026-02-02T00:00:00+00:00")
    );
    assert_eq!(
        request.time_end.as_deref(),
        Some("2026-02-02T01:00:00+00:00")
    );

    let facets = GetTimelineFacetsRequest {
        case_id: "case".into(),
        time_start: Some("2026-02-02T00:00:00Z".to_string()),
        time_end: None,
        event_type: None,
        bucket_count: Some(1),
    };
    assert!(transport::timeline::facets_request(facets).is_err());
}

#[test]
fn report_scope_defaults_include_structured_sections() {
    let scope = domain::report::ReportScope::default();
    assert!(scope.operating_system);
    assert!(scope.hardware);
    assert!(scope.browsers);
    assert!(scope.email);
    assert_eq!(
        serde_json::to_value(&scope)
            .unwrap()
            .as_object()
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn file_rows_request_preserves_show_hidden_and_page_range() {
    let request = transport::catalog::rows_request(
        from_value(
            "meow.evidence.v1.GetFileRowsRequest",
            json!({"parentId":"root","offset":"10","limit":50,"showHidden":true}),
        )
        .unwrap(),
    )
    .unwrap();

    assert_eq!(request.parent_id.as_deref(), Some("root"));
    assert_eq!(request.offset, 10);
    assert_eq!(request.limit, 50);
    assert!(request.show_hidden);
}

#[test]
fn file_tree_request_defaults_show_hidden_to_false() {
    let request = wire::GetFileTreeRequest::default();
    assert!(!request.show_hidden);
}

#[test]
fn file_children_request_preserves_show_hidden() {
    let request = transport::catalog::children_request(
        from_value(
            "meow.evidence.v1.GetFileChildrenRequest",
            json!({"parentId":"root","showHidden":true}),
        )
        .unwrap(),
    )
    .unwrap();

    assert_eq!(request.parent_id, "root");
    assert!(request.show_hidden);
}

#[test]
fn file_jump_context_request_preserves_file_reference_sort_and_limit() {
    let request = transport::catalog::jump_request(wire::GetFileJumpContextRequest {
        file_ref: Some(file_reference()),
        show_hidden: true,
        page_limit: Some(250),
        sort_key: wire::FileSortKey::ModifiedAt as i32,
        sort_direction: wire::FileSortDirection::Desc as i32,
    })
    .unwrap();

    assert_eq!(request.file_ref.local_id(), Some("file-1"));
    assert!(request.show_hidden);
    assert_eq!(request.page_limit, 250);
    assert!(matches!(
        request.sort_key,
        domain::file_catalog::FileSortKey::ModifiedAt
    ));
    assert!(matches!(
        request.sort_direction,
        domain::file_catalog::FileSortDirection::Desc
    ));
}

#[test]
fn deleted_recovery_requests_validate_source_and_bound_page_size() {
    let run: RunDeletedRecoveryRequest =
        serde_json::from_str(r#"{"dataSourceId":"source-1","partitionIndex":2}"#).unwrap();
    assert!(run.validate().is_ok());

    let mut list: ListDeletedRecoveriesRequest = serde_json::from_str(
        r#"{"dataSourceId":"source-1","partitionIndex":2,"offset":100,"limit":999999}"#,
    )
    .unwrap();
    list.validate().unwrap();
    assert_eq!(list.limit, 500);

    let invalid = RunDeletedRecoveryRequest {
        data_source_id: "../source".to_string(),
        partition_index: None,
    };
    assert!(invalid.validate().is_err());
}

#[test]
fn deleted_recovery_hash_search_normalizes_case_and_infers_algorithm() {
    let mut request: SearchDeletedRecoveriesByHashRequest = serde_json::from_str(
        r#"{"dataSourceId":"source-1","hash":"  D41D8CD98F00B204E9800998ECF8427E "}"#,
    )
    .unwrap();
    request.validate().unwrap();
    assert_eq!(request.hash, "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(
        request.algorithm().unwrap(),
        transport::dto::RecoveryHashAlgorithmDto::Md5
    );

    request.hash = "A".repeat(40);
    request.validate().unwrap();
    assert_eq!(
        request.algorithm().unwrap(),
        transport::dto::RecoveryHashAlgorithmDto::Sha1
    );
    request.hash = "B".repeat(64);
    request.validate().unwrap();
    assert_eq!(
        request.algorithm().unwrap(),
        transport::dto::RecoveryHashAlgorithmDto::Sha256
    );

    request.hash = "z".repeat(32);
    assert!(request.validate().is_err());
}

#[test]
fn deleted_recovery_content_requests_validate_identity_range_and_destination() {
    let recovery_id = format!("recovery:{}", "a".repeat(64));
    let mut read = ReadDeletedRecoveryRangeRequest {
        data_source_id: "source-1".to_string(),
        recovery_id: recovery_id.clone(),
        offset: 0,
        length: u32::MAX,
    };
    read.validate().unwrap();
    assert_eq!(read.length, 1024 * 1024);

    let export = ExportDeletedRecoveryRequest {
        data_source_id: "source-1".to_string(),
        recovery_id,
        destination_path: "D:/exports/recovered.bin".to_string(),
        overwrite: false,
    };
    export.validate().unwrap();

    read.recovery_id = "candidate-1".to_string();
    assert!(read.validate().is_err());
}

#[test]
fn artifact_detail_request_requires_a_reference() {
    assert!(
        transport::artifacts::artifact_request(GetArtifactByIdRequest { artifact_ref: None })
            .is_err()
    );
}

#[test]
fn artifact_rows_request_normalizes_family_and_preserves_offset() {
    let request = transport::artifacts::rows_request(GetArtifactRowsRequest {
        case_id: "case".into(),
        family: Some("  Registry  ".into()),
        offset: 25,
        limit: Some(500),
        cursor: None,
    })
    .unwrap();

    assert_eq!(request.family.as_deref(), Some("Registry"));
    assert_eq!(request.offset, 25);
    assert_eq!(request.limit, 500);
}

#[test]
fn artifact_rows_request_defaults_empty_family_and_page_limit() {
    let request = transport::artifacts::rows_request(GetArtifactRowsRequest {
        family: Some("   ".into()),
        ..Default::default()
    })
    .unwrap();

    assert!(request.family.is_none());
    assert_eq!(request.offset, 0);
    assert_eq!(request.limit, 100);
}

#[test]
fn timeline_cursor_rejects_offset_and_oversized_values() {
    let with_offset = GetTimelineEventsRequest {
        offset: 1,
        cursor: Some("v1.payload.digest".to_string()),
        ..Default::default()
    };
    assert!(transport::timeline::rows_request(with_offset).is_err());

    let oversized = GetTimelineEventsRequest {
        cursor: Some("x".repeat(transport::paging::MAX_OPAQUE_CURSOR_LENGTH + 1)),
        ..Default::default()
    };
    assert!(transport::timeline::rows_request(oversized).is_err());
}

#[test]
fn artifact_cursor_rejects_offset_and_oversized_values() {
    let with_offset = GetArtifactRowsRequest {
        offset: 1,
        cursor: Some("v1.payload.digest".to_string()),
        ..Default::default()
    };
    assert!(transport::artifacts::rows_request(with_offset).is_err());

    let oversized = GetArtifactRowsRequest {
        cursor: Some("x".repeat(transport::paging::MAX_OPAQUE_CURSOR_LENGTH + 1)),
        ..Default::default()
    };
    assert!(transport::artifacts::rows_request(oversized).is_err());
}

#[test]
fn search_cursor_rejects_offset_and_oversized_values() {
    let with_offset = transport::proto::meow::search::v1::SearchFilesRequest {
        query: "evidence".to_string(),
        match_path: false,
        entry_type: Default::default(),
        extensions: Vec::new(),
        data_source_ids: Vec::new(),
        sort_key: Default::default(),
        sort_direction: Default::default(),
        offset: 1,
        limit: Some(50),
        cursor: Some("v1.payload.digest".to_string()),
    };
    assert!(transport::search::request(with_offset).is_err());

    let oversized = transport::proto::meow::search::v1::SearchFilesRequest {
        query: "evidence".to_string(),
        match_path: false,
        entry_type: Default::default(),
        extensions: Vec::new(),
        data_source_ids: Vec::new(),
        sort_key: Default::default(),
        sort_direction: Default::default(),
        offset: 0,
        limit: Some(50),
        cursor: Some("x".repeat(transport::paging::MAX_OPAQUE_CURSOR_LENGTH + 1)),
    };
    assert!(transport::search::request(oversized).is_err());
}

#[test]
fn timeline_event_request_requires_a_reference() {
    assert!(
        transport::timeline::event_request(GetTimelineEventByIdRequest { event_ref: None })
            .is_err()
    );
}

#[test]
fn rebuild_timeline_projection_request_accepts_empty_body_and_camel_case_source() {
    let empty: RebuildTimelineProjectionRequest = from_value(
        "meow.timeline.projection.v1.RebuildTimelineProjectionRequest",
        json!({}),
    )
    .unwrap();
    assert!(empty.data_source_id.is_none());

    let scoped: RebuildTimelineProjectionRequest = from_value(
        "meow.timeline.projection.v1.RebuildTimelineProjectionRequest",
        json!({"dataSourceId":"ds-1"}),
    )
    .unwrap();
    assert_eq!(scoped.data_source_id.as_deref(), Some("ds-1"));
}
