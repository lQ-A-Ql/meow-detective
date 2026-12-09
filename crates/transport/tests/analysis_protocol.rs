use domain::analysis_query::{AnalysisParseStatusDto, AndroidPackageSummaryDto};
use prost::Message;
use transport::{
    analysis,
    proto::meow::{analysis::v1 as wire, common::v1 as common, evidence::v1 as evidence},
};

fn receipt() -> evidence::ReceiptRef {
    evidence::ReceiptRef {
        kind: evidence::ReceiptKind::SnapshotAnalysis as i32,
        generation: Some(evidence::GenerationRef {
            source_revision: Some(common::SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: 1,
            }),
            generation: "catalog-generation".into(),
        }),
        id: "receipt-1".into(),
    }
}

#[test]
fn android_summary_binary_preserves_u64_counts() {
    let encoded = analysis::android_packages(Ok(AndroidPackageSummaryDto {
        status: AnalysisParseStatusDto::Parsed,
        total_count: u64::MAX,
        page_total: 9_007_199_254_740_993,
        packages: Vec::new(),
        warnings: Vec::new(),
    }));
    let decoded = wire::AndroidPackageSummaryResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::android_package_summary_response::Result::Value(value)) = decoded.result else {
        panic!("successful Android summary required");
    };
    assert_eq!(value.status, wire::ParseStatus::Parsed as i32);
    assert_eq!(value.total_count, u64::MAX);
    assert_eq!(value.page_total, 9_007_199_254_740_993);
}

#[test]
fn source_query_requires_case_and_source_identity() {
    for (case_id, data_source_id) in [("", "source"), ("case", "")] {
        assert!(analysis::requests::source(wire::SourceRequest {
            case_id: case_id.into(),
            data_source_id: data_source_id.into(),
            result: Some(receipt()),
        })
        .is_err());
    }
    assert!(analysis::requests::source(wire::SourceRequest {
        case_id: "case".into(),
        data_source_id: "source".into(),
        result: None,
    })
    .is_err());
}

#[test]
fn source_page_preserves_offset_and_rejects_excessive_limits() {
    let page = analysis::requests::page(wire::SourcePageRequest {
        case_id: "case".into(),
        data_source_id: "source".into(),
        offset: u64::MAX,
        limit: 500,
        result: Some(receipt()),
    })
    .unwrap();
    assert_eq!(page.offset, u64::MAX);
    assert_eq!(page.source.case_id, "case");
    for limit in [0, 501, u32::MAX] {
        assert!(analysis::requests::page(wire::SourcePageRequest {
            case_id: "case".into(),
            data_source_id: "source".into(),
            offset: 0,
            limit,
            result: Some(receipt()),
        })
        .is_err());
    }
}

#[test]
fn evtx_view_presence_is_preserved_and_unknown_values_fail() {
    let request = || wire::EvtxEventRequest {
        case_id: "case".into(),
        data_source_id: "source".into(),
        offset: 0,
        limit: 100,
        view: None,
        result: Some(receipt()),
    };
    assert!(analysis::requests::evtx(request()).unwrap().view.is_none());
    for view in [wire::EvtxEventView::Unspecified as i32, i32::MAX] {
        let mut selected = request();
        selected.view = Some(view);
        assert!(analysis::requests::evtx(selected).is_err());
    }
}
