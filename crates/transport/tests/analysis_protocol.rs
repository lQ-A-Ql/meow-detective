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
        result: None,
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
fn plugin_page_preserves_the_receipt_record_reference_and_origin() {
    use domain::{
        analysis_query::{
            AnalysisRecordIdentityDto, PluginArtifactEntryDto, PluginFamilyEntriesDto,
        },
        evidence_lineage::{EvidenceRef, GenerationRef},
        query_page::{ResultOrigin, ResultPublication},
        ArtifactId,
    };
    let expected_receipt = transport::receipt_reference::from_proto(receipt()).unwrap();
    let reference = EvidenceRef::artifact(
        GenerationRef::new(
            expected_receipt.generation().source_revision().clone(),
            "artifact-generation",
        )
        .unwrap(),
        ArtifactId("record".into()),
    )
    .unwrap();
    let encoded = analysis::plugin_entries(Ok(PluginFamilyEntriesDto {
        result: Some(expected_receipt.clone()),
        plugin_id: "plugin".into(),
        family: "family".into(),
        total_count: 1,
        truncated: false,
        entries: vec![PluginArtifactEntryDto {
            identity: Some(AnalysisRecordIdentityDto {
                evidence_ref: reference.clone(),
                origin: ResultOrigin {
                    storage_generation: "source.fjall.build.analysis-original".into(),
                    record_revision: u64::MAX,
                    publication: ResultPublication::Confirmed,
                },
            }),
            artifact_id: "record".into(),
            file_id: "file".into(),
            source_path: "source".into(),
            title: "record".into(),
            summary: "published".into(),
            confidence: None,
            attrs: Default::default(),
            created_at: "2026-12-11T00:00:00Z".into(),
        }],
    }));
    let response = wire::PluginFamilyEntriesResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::plugin_family_entries_response::Result::Value(page)) = response.result else {
        panic!("published plugin page required");
    };
    assert_eq!(
        transport::receipt_reference::from_proto(page.result.unwrap()).unwrap(),
        expected_receipt
    );
    let identity = page.entries[0].identity.as_ref().unwrap();
    assert_eq!(
        transport::evidence_reference::from_proto(identity.evidence_ref.as_ref().unwrap()).unwrap(),
        reference
    );
    let origin = identity.origin.as_ref().unwrap();
    assert_eq!(origin.record_revision, u64::MAX);
    assert_eq!(
        origin.publication,
        common::ResultPublicationState::Confirmed as i32
    );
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
