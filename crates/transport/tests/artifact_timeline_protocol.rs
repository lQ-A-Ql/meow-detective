use std::collections::BTreeMap;

use domain::{
    artifact_query::ArtifactRow,
    timeline::query::{
        TimelineFacetCount, TimelineFacets, TimelineHistogramBucket,
        TimelineProjectionSourceStatus, TimelineProjectionState, TimelineProjectionStatus,
    },
};
use prost::Message;
use transport::proto::meow::{
    artifacts::v1 as artifacts,
    common::v1::attribute_value,
    timeline::{facets::v1 as facets, projection::v1 as projection},
};

#[test]
fn artifact_binary_preserves_attribute_integer_precision_and_optional_presence() {
    let bytes = transport::artifacts::row_response(Ok(ArtifactRow {
        id: "ds:source:artifact-1".into(),
        artifact_type: "LinuxJournal".into(),
        title: "service".into(),
        summary: String::new(),
        source_object_id: Some("ds:source:file-1".into()),
        extractor_id: Some("journal".into()),
        extractor_version: None,
        confidence: Some(0.0),
        source_attribution: None,
        created_at: "2026-12-07T00:00:00Z".into(),
        attrs: BTreeMap::from([
            ("unsigned".into(), serde_json::json!(u64::MAX)),
            ("signed".into(), serde_json::json!(i64::MIN)),
            (
                "nested".into(),
                serde_json::json!({"values": [null, true, "entry"]}),
            ),
        ]),
        evidence_ref: Some(
            domain::evidence_lineage::EvidenceRef::artifact(
                domain::evidence_lineage::GenerationRef::new(
                    domain::structure::SourceRevisionRef {
                        case_id: "case".into(),
                        source_id: "source".into(),
                        revision: 1,
                    },
                    "result-generation",
                )
                .unwrap(),
                domain::ArtifactId("artifact-1".into()),
            )
            .unwrap(),
        ),
        origin: Some(domain::query_page::ResultOrigin {
            storage_generation: "source.fjall.build.analysis".into(),
            record_revision: 2,
            publication: domain::query_page::ResultPublication::Unconfirmed,
        }),
        source_ref: None,
    }));
    let response = artifacts::GetArtifactByIdResponse::decode(bytes.as_slice()).unwrap();
    let artifacts::get_artifact_by_id_response::Result::Value(row) = response.result.unwrap()
    else {
        panic!("artifact must encode successfully");
    };
    assert_eq!(row.confidence, Some(0.0));
    assert_eq!(row.extractor_version, None);
    assert_eq!(row.source_object_id.as_deref(), Some("ds:source:file-1"));
    let reference = row.evidence_ref.clone().unwrap();
    let request = artifacts::GetArtifactByIdRequest {
        artifact_ref: Some(reference),
    };
    let reference = transport::artifacts::artifact_request(request).unwrap();
    assert_eq!(
        reference.kind(),
        domain::evidence_lineage::EvidenceKind::Artifact
    );
    let wrong = transport::proto::meow::timeline::v1::GetTimelineEventByIdRequest {
        event_ref: Some(transport::evidence_reference::to_proto(&reference).unwrap()),
    };
    assert!(transport::timeline::event_request(wrong).is_err());
    assert!(matches!(
        row.attrs["unsigned"].value,
        Some(attribute_value::Value::UnsignedInteger(u64::MAX))
    ));
    assert!(matches!(
        row.attrs["signed"].value,
        Some(attribute_value::Value::SignedInteger(i64::MIN))
    ));
    assert!(matches!(
        row.attrs["nested"].value,
        Some(attribute_value::Value::Object(_))
    ));
}

#[test]
fn timeline_facets_json_and_binary_preserve_uint64_counts() {
    let value = transport::timeline::facets(TimelineFacets {
        total_events: u64::MAX,
        start_ts: Some("2026-12-07T00:00:00Z".into()),
        end_ts: Some("2026-12-07T00:01:00Z".into()),
        event_types: vec![TimelineFacetCount {
            value: "service".into(),
            count: u64::MAX,
        }],
        data_sources: vec![],
        histogram: vec![TimelineHistogramBucket {
            start_ts: "2026-12-07T00:00:00Z".into(),
            end_ts: "2026-12-07T00:01:00Z".into(),
            count: u64::MAX,
        }],
    });
    let binary = value.encode_to_vec();
    assert_eq!(
        facets::TimelineFacets::decode(binary.as_slice())
            .unwrap()
            .total_events,
        u64::MAX
    );
    let json =
        transport::proto_json::to_value("meow.timeline.facets.v1.TimelineFacets", &value).unwrap();
    assert_eq!(json["totalEvents"], u64::MAX.to_string());
    assert_eq!(json["histogram"][0]["count"], u64::MAX.to_string());
}

#[test]
fn timeline_projection_preserves_zero_resource_presence_and_typed_errors() {
    let bytes = transport::timeline::projection_response(Ok(TimelineProjectionStatus {
        state: TimelineProjectionState::Deferred,
        sources: vec![TimelineProjectionSourceStatus {
            data_source_id: "source".into(),
            state: TimelineProjectionState::Deferred,
            identity: Some("generation".into()),
            inserted_events: 0,
            required_bytes: Some(0),
            available_bytes: None,
            reason: Some("cancelled".into()),
            updated_at: None,
        }],
    }));
    let decoded =
        projection::GetTimelineProjectionStatusResponse::decode(bytes.as_slice()).unwrap();
    let projection::get_timeline_projection_status_response::Result::Value(value) =
        decoded.result.unwrap()
    else {
        panic!("projection must encode successfully");
    };
    assert_eq!(value.sources[0].required_bytes, Some(0));
    assert_eq!(value.sources[0].available_bytes, None);
    let bytes =
        transport::timeline::rebuild_response(Err(transport::CommandError::no_active_case()));
    let decoded = projection::RebuildTimelineProjectionResponse::decode(bytes.as_slice()).unwrap();
    assert!(matches!(
        decoded.result,
        Some(projection::rebuild_timeline_projection_response::Result::Error(_))
    ));
}
