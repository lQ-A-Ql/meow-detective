use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef, LineageDirection},
    structure::SourceRevisionRef,
};
use prost::Message;
use transport::{evidence_reference, lineage, proto::meow::lineage::v1 as wire};

#[test]
fn request_keeps_the_complete_reference_and_rejects_wrong_cases_and_budgets() {
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    };
    let subject =
        EvidenceRef::target(GenerationRef::new(source, "generation").unwrap(), "target").unwrap();
    let message = wire::ReadLineageRequest {
        case_id: "case".into(),
        subject: Some(evidence_reference::to_proto(&subject).unwrap()),
        direction: wire::Direction::Reverse as i32,
        relations: vec!["required_input".into()],
        max_depth: 8,
        max_nodes: 64,
        max_edges: 256,
        page_size: 32,
        page_bytes: 1024 * 1024,
        include_execution: true,
        cursor: None,
    };
    let decoded = wire::ReadLineageRequest::decode(message.encode_to_vec().as_slice()).unwrap();
    let request = lineage::request(decoded).unwrap();
    assert_eq!(request.subject, subject);
    assert_eq!(request.direction, LineageDirection::Reverse);
    let mut wrong = message.clone();
    wrong.case_id = "other".into();
    assert!(lineage::request(wrong).is_err());
    let mut zero = message.clone();
    zero.max_nodes = 0;
    assert!(lineage::request(zero).is_err());
    let mut duplicate = message;
    duplicate.relations.push("required_input".into());
    assert!(lineage::request(duplicate).is_err());
}

#[test]
fn binary_page_preserves_exact_counters_and_source_identity() {
    use transport::dto::evidence_lineage::{
        EvidenceLineageAvailabilityDto, EvidenceLineageEntryDto, EvidenceLineageKindDto,
        EvidenceLineageNodeSummaryDto, EvidenceLineagePageDto, EvidenceLineageReferenceDto,
    };
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    };
    let subject = EvidenceRef::source_revision(source).unwrap();
    let text = serde_json::to_string(&subject).unwrap();
    let page = EvidenceLineagePageDto {
        subject_json: text.clone(),
        manifest_sha256: "a".repeat(64),
        high_water: u64::MAX.to_string(),
        entries: vec![EvidenceLineageEntryDto::Node {
            reference_json: text.clone(),
            depth: 0,
            availability_json: r#"{"status":"available"}"#.into(),
            linked: false,
            summary: EvidenceLineageNodeSummaryDto {
                reference: EvidenceLineageReferenceDto {
                    reference_json: text,
                    kind: EvidenceLineageKindDto::SourceRevision,
                    case_id: "case".into(),
                    source_id: Some("source".into()),
                    revision: Some(u64::MAX.to_string()),
                    generation: None,
                    local_id: None,
                    observation_id: None,
                    object_version_id: None,
                    assertion_version_id: None,
                    receipt_id: None,
                },
                availability: EvidenceLineageAvailabilityDto::Available,
            },
        }],
        nodes_visited: "9007199254740993".into(),
        edges_visited: "0".into(),
        stop_reasons: Vec::new(),
        next_cursor: None,
    };
    let bytes = lineage::response(Some(subject.clone()), Ok(page));
    let response = wire::ReadLineageResponse::decode(bytes.as_slice()).unwrap();
    let wire::read_lineage_response::Result::Value(page) = response.result.unwrap() else {
        unreachable!()
    };
    assert_eq!(page.high_water, u64::MAX);
    assert_eq!(page.nodes_visited, 9_007_199_254_740_993);
    assert_eq!(
        evidence_reference::from_proto(&page.subject.unwrap()).unwrap(),
        subject
    );
    let wire::entry::Entry::Node(node) = page.entries[0].entry.as_ref().unwrap() else {
        unreachable!()
    };
    assert!(!node.linked);
    assert_eq!(
        node.summary
            .as_ref()
            .unwrap()
            .reference
            .as_ref()
            .unwrap()
            .revision,
        Some(u64::MAX)
    );
}
