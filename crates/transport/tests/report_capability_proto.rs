use domain::{
    capability::{
        CapabilityKind, CapabilityMatrix, CapabilityProgress, CapabilityState, SourceCapability,
    },
    evidence_lineage::{GenerationRef, ReceiptKind, ReceiptRef},
    report::{ExportReportRequest, ReportFormat, ReportHistoryItem, ReportScope, ReportStatus},
    structure::SourceRevisionRef,
};
use prost::Message;
use transport::proto::meow::{capability::v1 as capability, report::v1 as report};

fn receipt() -> ReceiptRef {
    ReceiptRef::new(
        ReceiptKind::SnapshotAnalysis,
        GenerationRef::new(
            SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: u64::MAX,
            },
            "catalog",
        )
        .unwrap(),
        "analysis-receipt",
    )
    .unwrap()
}

#[test]
fn report_binary_history_preserves_receipt_revision_file_size_and_presence() {
    let encoded = transport::report::export_response(Ok(ReportHistoryItem {
        id: "report".into(),
        file_name: "report.json".into(),
        created_by: "examiner".into(),
        created_at: "2026-12-07T00:00:00Z".into(),
        status: ReportStatus::Completed,
        progress: Some(0),
        request: ExportReportRequest {
            case_id: "case".into(),
            format: ReportFormat::Json,
            scope: ReportScope::default(),
            data_source_id: Some("source".into()),
            analysis_receipts: vec![receipt()],
        },
        error_code: None,
        error_message: None,
        file_size: Some(u64::MAX),
        sha256: None,
    }));
    let decoded = report::ExportReportResponse::decode(encoded.as_slice()).unwrap();
    let Some(report::export_report_response::Result::Value(value)) = decoded.result else {
        panic!("report response must contain its value");
    };
    assert_eq!(value.file_size, Some(u64::MAX));
    assert_eq!(value.progress, Some(0));
    assert_eq!(value.status, report::ReportStatus::Completed as i32);
    assert!(value.error_code.is_none());
    let request = transport::report::export_request(value.request.unwrap()).unwrap();
    assert_eq!(request.analysis_receipts, vec![receipt()]);
    assert_eq!(request.format, ReportFormat::Json);
}

#[test]
fn report_document_proto_json_preserves_confirmed_receipts_and_dynamic_counts() {
    let document = transport::report::document(domain::report::ReportDocument {
        case_id: "case".into(),
        case_name: "Report mapping".into(),
        case_number: None,
        examiner: None,
        generated_at: "2026-12-07T00:00:00Z".into(),
        scope: ReportScope::default(),
        sources: vec![domain::report::ReportSource {
            data_source_id: "source".into(),
            name: "Evidence".into(),
            platform: "windows".into(),
            generation: "source.fjall.build.analysis-selected".into(),
            analysis_receipt: receipt(),
            result_sha256: "a".repeat(64),
            result_manifest_blake3: "b".repeat(64),
            hash_status: "pending".into(),
            summary_available: true,
            summary: domain::report::ReportSourceSummary {
                browsers: domain::report::ReportSection {
                    record_count: 9_007_199_254_740_993,
                    counts: [("visits".into(), u64::MAX)].into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        }],
    });
    let json = transport::proto_json::to_value("meow.report.v1.ReportDocument", &document).unwrap();
    let source = &json["sources"][0];
    assert_eq!(source["resultSha256"], "a".repeat(64));
    assert_eq!(source["resultManifestBlake3"], "b".repeat(64));
    assert!(source.get("resultManifestSha256").is_none());
    assert_eq!(
        source["analysisReceipt"]["kind"],
        "RECEIPT_KIND_SNAPSHOT_ANALYSIS"
    );
    assert_eq!(
        source["analysisReceipt"]["generation"]["sourceRevision"]["revision"],
        u64::MAX.to_string()
    );
    assert_eq!(
        source["summary"]["browsers"]["recordCount"],
        "9007199254740993"
    );
    assert_eq!(
        source["summary"]["browsers"]["counts"]["visits"],
        u64::MAX.to_string()
    );
    let selected_receipt = source["analysisReceipt"].clone();
    let decoded: report::ReportDocument =
        transport::proto_json::from_value("meow.report.v1.ReportDocument", json).unwrap();
    assert_eq!(decoded, document);
    let request: report::GetAnalysisReportRequest = transport::proto_json::from_value(
        "meow.report.v1.GetAnalysisReportRequest",
        serde_json::json!({
            "dataSourceId": "source",
            "analysisReceipts": [selected_receipt],
        }),
    )
    .unwrap();
    assert_eq!(
        transport::receipt_reference::from_proto(request.analysis_receipts[0].clone()).unwrap(),
        receipt()
    );
}

#[test]
fn report_requests_reject_missing_scope_invalid_formats_and_unset_receipts() {
    let mut request = report::ExportReportRequest {
        case_id: "case".into(),
        format: report::ReportFormat::Json as i32,
        scope: Some(report::ReportScope {
            operating_system: true,
            hardware: false,
            browsers: false,
            email: true,
        }),
        data_source_id: None,
        analysis_receipts: vec![],
    };
    request.analysis_receipts.push(Default::default());
    assert!(transport::report::export_request(request.clone()).is_err());
    request.analysis_receipts.clear();
    request.format = i32::MAX;
    assert!(transport::report::export_request(request.clone()).is_err());
    request.format = report::ReportFormat::Json as i32;
    request.scope = None;
    assert!(transport::report::export_request(request).is_err());
}

#[test]
fn report_enum_conversions_require_explicit_known_values() {
    for format in [
        ReportFormat::Html,
        ReportFormat::Csv,
        ReportFormat::Json,
        ReportFormat::Markdown,
    ] {
        assert_eq!(
            transport::report::format_from_proto(transport::report::format_to_proto(format) as i32)
                .unwrap(),
            format
        );
    }
    for (status, expected) in [
        (ReportStatus::Running, report::ReportStatus::Running),
        (ReportStatus::Completed, report::ReportStatus::Completed),
        (ReportStatus::Failed, report::ReportStatus::Failed),
        (ReportStatus::Cancelled, report::ReportStatus::Cancelled),
    ] {
        assert_eq!(transport::report::status_to_proto(status), expected);
    }
    for invalid in [0, -1, i32::MAX] {
        assert!(transport::report::format_from_proto(invalid).is_err());
    }
}

#[test]
fn capability_binary_matrix_preserves_counters_and_exact_result_reference() {
    let encoded = transport::capability::matrix_response(Ok(CapabilityMatrix {
        sources: vec![SourceCapability {
            data_source_id: "source".into(),
            capability: CapabilityKind::Artifacts,
            state: CapabilityState::Ready,
            revision: i64::MAX,
            progress: Some(CapabilityProgress {
                done: 9_007_199_254_740_993,
                total: Some(u64::MAX),
                phase: None,
            }),
            detail: None,
            error_code: None,
            derived: false,
            updated_at: "2026-12-07T00:00:00Z".into(),
            active_attempt: None,
            result_receipt: Some(receipt()),
            result_sha256: Some("a".repeat(64)),
        }],
    }));
    let decoded = capability::CapabilityMatrixResponse::decode(encoded.as_slice()).unwrap();
    let Some(capability::capability_matrix_response::Result::Value(value)) = decoded.result else {
        panic!("capability response must contain its value");
    };
    let source = &value.sources[0];
    assert_eq!(source.revision, i64::MAX);
    assert_eq!(
        source.capability,
        capability::CapabilityKind::Artifacts as i32
    );
    assert_eq!(source.state, capability::CapabilityState::Ready as i32);
    assert_eq!(
        source.progress.as_ref().unwrap().done,
        9_007_199_254_740_993
    );
    assert_eq!(source.progress.as_ref().unwrap().total, Some(u64::MAX));
    assert_eq!(
        transport::receipt_reference::from_proto(source.result_receipt.clone().unwrap()).unwrap(),
        receipt()
    );
}

#[test]
fn capability_enum_conversions_require_explicit_known_values() {
    for kind in [
        CapabilityKind::Catalog,
        CapabilityKind::Search,
        CapabilityKind::Timeline,
        CapabilityKind::Graph,
        CapabilityKind::PlatformFacts,
        CapabilityKind::Artifacts,
    ] {
        assert_eq!(
            transport::capability::kind_from_proto(
                transport::capability::kind_to_proto(kind) as i32
            )
            .unwrap(),
            kind
        );
        assert_eq!(
            CapabilityKind::from_storage_str(kind.as_str()).unwrap(),
            kind
        );
    }
    for (state, expected) in [
        (
            CapabilityState::Pending,
            capability::CapabilityState::Pending,
        ),
        (CapabilityState::Queued, capability::CapabilityState::Queued),
        (
            CapabilityState::Running,
            capability::CapabilityState::Running,
        ),
        (CapabilityState::Ready, capability::CapabilityState::Ready),
        (
            CapabilityState::Partial,
            capability::CapabilityState::Partial,
        ),
        (
            CapabilityState::Deferred,
            capability::CapabilityState::Deferred,
        ),
        (CapabilityState::Failed, capability::CapabilityState::Failed),
        (CapabilityState::Stale, capability::CapabilityState::Stale),
        (
            CapabilityState::Cancelled,
            capability::CapabilityState::Cancelled,
        ),
        (
            CapabilityState::NotApplicable,
            capability::CapabilityState::NotApplicable,
        ),
    ] {
        assert_eq!(transport::capability::state_to_proto(state), expected);
        assert_eq!(
            CapabilityState::from_storage_str(state.as_str()).unwrap(),
            state
        );
    }
    for invalid in [0, -1, i32::MAX] {
        assert!(transport::capability::kind_from_proto(invalid).is_err());
        assert!(
            transport::capability::request(capability::SourceCapabilityRequest {
                case_id: "case".into(),
                data_source_id: "source".into(),
                capability: invalid,
            })
            .is_err()
        );
    }
}

#[test]
fn capability_requests_require_the_case_of_the_original_query() {
    assert!(transport::capability::matrix_request(Default::default()).is_err());
    assert_eq!(
        transport::capability::matrix_request(capability::GetSourceCapabilitiesRequest {
            case_id: "original-case".into(),
        })
        .unwrap(),
        "original-case"
    );
    let mut request = capability::SourceCapabilityRequest {
        case_id: "original-case".into(),
        data_source_id: "source".into(),
        capability: capability::CapabilityKind::Timeline as i32,
    };
    assert_eq!(
        transport::capability::request(request.clone()).unwrap(),
        (
            "original-case".into(),
            "source".into(),
            CapabilityKind::Timeline
        )
    );
    request.case_id.clear();
    assert!(transport::capability::request(request).is_err());
}

#[test]
fn report_and_capability_errors_use_the_generated_error_branch() {
    let bytes = transport::report::save_response(Err(transport::CommandError::invalid_input(
        "invalid request",
    )));
    let decoded = report::SaveReportResponse::decode(bytes.as_slice()).unwrap();
    assert!(matches!(
        decoded.result,
        Some(report::save_report_response::Result::Error(_))
    ));
    let bytes = transport::capability::matrix_response(Err(transport::CommandError::conflict(
        "case changed",
    )));
    let decoded = capability::CapabilityMatrixResponse::decode(bytes.as_slice()).unwrap();
    assert!(matches!(
        decoded.result,
        Some(capability::capability_matrix_response::Result::Error(_))
    ));
}
