use domain::analysis_query::EvtxEventViewDto;
use serde_json::json;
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
use transport::{
    deleted_recovery as recovery, proto::meow::recovery::deleted::v1 as recovery_wire,
};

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
    let request: transport::proto::meow::analysis::classification::v1::GetFileClassificationBoardRequest =
        from_value(
            "meow.analysis.classification.v1.GetFileClassificationBoardRequest",
            json!({"caseId":"case-1","dataSourceId":"ds-1","sampleSize":1000}),
        ).expect("classification request must deserialize");

    assert_eq!(request.case_id, "case-1");
    assert_eq!(request.data_source_id, "ds-1");
    assert_eq!(request.sample_size, Some(1000));
}

#[test]
fn evtx_summary_request_preserves_view_and_page_size() {
    let request = transport::analysis::requests::evtx(
        transport::proto::meow::analysis::v1::EvtxEventRequest {
            case_id: "case".into(),
            data_source_id: "ds-1".into(),
            offset: 500,
            limit: 500,
            view: Some(transport::proto::meow::analysis::v1::EvtxEventView::Process as i32),
            result: Some(transport::proto::meow::evidence::v1::ReceiptRef {
                kind: transport::proto::meow::evidence::v1::ReceiptKind::SnapshotAnalysis as i32,
                generation: Some(transport::proto::meow::evidence::v1::GenerationRef {
                    source_revision: Some(transport::proto::meow::common::v1::SourceRevisionRef {
                        case_id: "case".into(),
                        source_id: "ds-1".into(),
                        revision: 1,
                    }),
                    generation: "catalog".into(),
                }),
                id: "receipt-1".into(),
            }),
        },
    )
    .unwrap();
    assert_eq!(request.view, Some(EvtxEventViewDto::Process));
    assert_eq!(request.page.offset, 500);
    assert_eq!(request.page.limit, 500);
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
        batch_id: None,
        time_start: Some("2026-02-02T00:00:00Z".to_string()),
        time_end: None,
        event_type: None,
        bucket_count: Some(1),
    };
    assert!(transport::timeline::facets_request(facets).is_err());
}

#[test]
fn timeline_rows_and_facets_preserve_the_same_explicit_batch() {
    for id in ["batch-a", "  "] {
        let rows = transport::timeline::rows_request(GetTimelineEventsRequest {
            batch_id: Some(id.into()),
            ..Default::default()
        });
        let facets = transport::timeline::facets_request(GetTimelineFacetsRequest {
            batch_id: Some(id.into()),
            ..Default::default()
        });
        if id.trim().is_empty() {
            assert!(rows.is_err());
            assert!(facets.is_err());
        } else {
            assert_eq!(rows.unwrap().batch_id.as_deref(), Some(id));
            assert_eq!(facets.unwrap().batch_id.as_deref(), Some(id));
        }
    }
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
    let request = transport::catalog::rows_request(wire::GetFileRowsRequest {
        directory_ref: Some(file_reference()),
        offset: 10,
        limit: Some(50),
        show_hidden: true,
        ..Default::default()
    })
    .unwrap();

    assert_eq!(request.directory_ref.local_id(), Some("file-1"));
    assert_eq!(request.options.offset, 10);
    assert_eq!(request.options.limit, 50);
    assert!(request.options.show_hidden);
    assert!(transport::catalog::rows_request(wire::GetFileRowsRequest::default()).is_err());
}

#[test]
fn file_tree_request_defaults_show_hidden_to_false() {
    let request = wire::GetFileTreeRequest::default();
    assert!(!request.show_hidden);
}

#[test]
fn file_children_request_preserves_show_hidden() {
    let request = transport::catalog::children_request(wire::GetFileChildrenRequest {
        directory_ref: Some(file_reference()),
        show_hidden: true,
        ..Default::default()
    })
    .unwrap();

    assert_eq!(request.directory_ref.local_id(), Some("file-1"));
    assert!(request.show_hidden);
    assert!(transport::catalog::children_request(wire::GetFileChildrenRequest::default()).is_err());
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
    let run = recovery_wire::RunDeletedRecoveryRequest {
        case_id: "case".into(),
        data_source_id: "source-1".into(),
        partition_index: Some(2),
    };
    assert!(recovery::run_request(run).is_ok());
    let list = recovery_wire::ListDeletedRecoveriesRequest {
        case_id: "case".into(),
        data_source_id: "source-1".into(),
        partition_index: 2,
        offset: 100,
        limit: 999_999,
    };
    assert!(recovery::list_request(list).is_err());
    let invalid = recovery_wire::RunDeletedRecoveryRequest {
        case_id: "case".into(),
        data_source_id: "../source".to_string(),
        partition_index: None,
    };
    assert!(recovery::run_request(invalid).is_err());
}

#[test]
fn deleted_recovery_hash_search_normalizes_case_and_infers_algorithm() {
    let (mut request, algorithm) =
        recovery::hash_request(recovery_wire::SearchDeletedRecoveriesByHashRequest {
            case_id: "case".into(),
            data_source_id: "source-1".into(),
            hash: "  D41D8CD98F00B204E9800998ECF8427E ".into(),
        })
        .unwrap();
    assert_eq!(request.hash, "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(
        algorithm,
        domain::deleted_recovery::RecoveryHashAlgorithm::Md5
    );

    request.hash = "A".repeat(40);
    let (mut request, algorithm) = recovery::hash_request(request).unwrap();
    assert_eq!(
        algorithm,
        domain::deleted_recovery::RecoveryHashAlgorithm::Sha1
    );
    request.hash = "B".repeat(64);
    let (mut request, algorithm) = recovery::hash_request(request).unwrap();
    assert_eq!(
        algorithm,
        domain::deleted_recovery::RecoveryHashAlgorithm::Sha256
    );

    request.hash = "z".repeat(32);
    assert!(recovery::hash_request(request).is_err());
}

#[test]
fn deleted_recovery_content_requests_validate_identity_range_and_destination() {
    let recovery_id = format!("recovery:{}", "a".repeat(64));
    let mut read = recovery_wire::ReadDeletedRecoveryRangeRequest {
        case_id: "case".into(),
        data_source_id: "source-1".to_string(),
        recovery_id: recovery_id.clone(),
        offset: 0,
        length: u32::MAX,
    };
    assert!(recovery::range_request(read.clone()).is_err());
    read.length = 1024 * 1024;
    recovery::range_request(read.clone()).unwrap();

    let export = recovery_wire::ExportDeletedRecoveryRequest {
        case_id: "case".into(),
        data_source_id: "source-1".to_string(),
        recovery_id,
        destination_path: "D:/exports/recovered.bin".to_string(),
        overwrite: false,
    };
    recovery::export_request(export).unwrap();

    read.recovery_id = "candidate-1".to_string();
    assert!(recovery::range_request(read).is_err());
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
        cursor: Some("x".repeat(infrastructure::paging::MAX_OPAQUE_CURSOR_LENGTH + 1)),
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
        cursor: Some("x".repeat(infrastructure::paging::MAX_OPAQUE_CURSOR_LENGTH + 1)),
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
        cursor: Some("x".repeat(infrastructure::paging::MAX_OPAQUE_CURSOR_LENGTH + 1)),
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
