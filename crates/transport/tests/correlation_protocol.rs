use domain::{
    analysis_query as model,
    evidence_lineage::{EvidenceRef, GenerationRef},
    graph_query::{GraphProvenanceEntry, GraphQueryResult},
    structure::SourceRevisionRef,
    FileEntryId, GraphNode, NodeType,
};
use prost::Message;
use serde_json::json;
use transport::{
    correlation, graph,
    proto::meow::{correlation::v1 as wire, graph::v1 as graph_wire},
};

fn reference() -> EvidenceRef {
    EvidenceRef::file(
        GenerationRef::new(
            SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: u64::MAX,
            },
            "catalog",
        )
        .unwrap(),
        FileEntryId("42".into()),
    )
    .unwrap()
}

fn jump() -> model::CorrelationJumpTarget {
    model::CorrelationJumpTarget {
        route: "/files".into(),
        target_id: "ds:source:42".into(),
        label: "file".into(),
        evidence_ref: Some(reference()),
    }
}

fn provenance() -> model::CorrelationProvenance {
    model::CorrelationProvenance {
        source_kind: "artifact".into(),
        source_record_id: "ds:source:artifact".into(),
        source_label: "source".into(),
        producer: Some("parser".into()),
        producer_version: None,
        guarantee_level: model::VerificationGuaranteeLevelDto::Guaranteed,
        warning_summary: vec!["warning".into()],
    }
}

fn node(id: &str) -> model::CorrelationNode {
    model::CorrelationNode {
        id: id.into(),
        kind: model::CorrelationNodeKind::File,
        title: "file".into(),
        subtitle: None,
        source_object_id: Some("ds:source:42".into()),
        related_count: 1,
        badges: vec!["evidence".into()],
        jumps: vec![jump()],
    }
}

fn snapshot() -> model::CorrelationSnapshot {
    model::CorrelationSnapshot {
        generated_at: "2026-12-08T00:00:00Z".into(),
        node_count: 1,
        edge_count: 1,
        cluster_count: 1,
        lead_count: 1,
        family_coverage: vec![model::CorrelationFamilyCoverageDto {
            family: "Browser".into(),
            display_name: "Browser".into(),
            status: model::CorrelationCoverageStatusDto::Covered,
            lead_count: 1,
            high_confidence_lead_count: 1,
            review_lead_count: 0,
            cluster_count: 1,
            sample_signals: vec!["path".into()],
        }],
        nodes: vec![node("node")],
        edges: vec![model::CorrelationEdge {
            id: "edge".into(),
            kind: model::CorrelationEdgeKind::PathMatch,
            from_node_id: "node".into(),
            to_node_id: "artifact".into(),
            summary: "same path".into(),
            confidence: model::CorrelationConfidence::Direct,
        }],
        clusters: vec![model::CorrelationCluster {
            id: "cluster".into(),
            title: "cluster".into(),
            summary: "correlation".into(),
            confidence: model::CorrelationConfidence::Strong,
            families: vec!["Browser".into()],
            primary_file_id: "ds:source:42".into(),
            artifact_count: 1,
            timeline_count: 0,
            node_ids: vec!["node".into()],
            edge_ids: vec!["edge".into()],
            provenance: vec![provenance()],
        }],
        leads: vec![model::CorrelationLead {
            id: "lead".into(),
            title: "lead".into(),
            summary: "correlation".into(),
            confidence: model::CorrelationConfidence::Weak,
            families: vec!["Browser".into()],
            primary_file_id: "ds:source:42".into(),
            supporting_node_ids: vec!["node".into()],
            match_signals: vec!["path".into()],
            jumps: vec![jump()],
            provenance: vec![provenance()],
            caveats: vec!["review".into()],
        }],
    }
}

#[test]
fn correlation_binary_page_preserves_records_and_full_evidence_identity() {
    let page = correlation::page(snapshot(), 0, 50).unwrap();
    let page = wire::CorrelationSnapshotPage::decode(page.encode_to_vec().as_slice()).unwrap();
    assert_eq!(page.nodes.len(), 1);
    assert_eq!(page.edges[0].kind, wire::EdgeKind::PathMatch as i32);
    assert_eq!(page.clusters[0].confidence, wire::Confidence::Strong as i32);
    assert_eq!(page.leads[0].caveats, ["review"]);
    assert_eq!(page.family_coverage[0].family, "Browser");
    assert!(page.clusters[0].provenance[0].producer_version.is_none());
    for jump in [&page.nodes[0].jumps[0], &page.leads[0].jumps[0]] {
        assert_eq!(jump.target_id, "ds:source:42");
        assert_eq!(
            transport::evidence_reference::from_proto(jump.evidence_ref.as_ref().unwrap(),)
                .unwrap(),
            reference()
        );
    }
    let json =
        transport::proto_json::to_value("meow.correlation.v1.CorrelationSnapshotPage", &page)
            .unwrap();
    assert_eq!(
        json["nodes"][0]["jumps"][0]["evidenceRef"]["file"]["generation"]["sourceRevision"]
            ["revision"],
        u64::MAX.to_string()
    );
    assert_eq!(json["edges"][0]["confidence"], "CONFIDENCE_DIRECT");
}

#[test]
fn correlation_request_preserves_integer_position_and_rejects_invalid_bounds() {
    assert_eq!(correlation::request(&json!({})).unwrap(), (0, 50));
    assert_eq!(
        correlation::request(&json!({"offset":"9007199254740993","limit":1})).unwrap(),
        (9_007_199_254_740_993, 1)
    );
    for value in [
        json!({"limit":0}),
        json!({"limit":101}),
        json!({"offset":-1}),
        json!({"offset":u64::MAX.to_string(),"limit":1}),
        json!({"limit":1,"sql":"select 1"}),
        json!([]),
    ] {
        assert!(correlation::request(&value).is_err(), "{value}");
    }
}

#[test]
fn pagination_selects_records_before_protocol_conversion_and_retains_totals() {
    let mut snapshot = snapshot();
    let mut excluded = node("unbound");
    excluded.jumps[0].evidence_ref = None;
    snapshot.nodes = vec![excluded, node("selected"), node("next")];
    snapshot.node_count = 3;
    let page = correlation::page(snapshot, 1, 1).unwrap();
    assert_eq!(page.node_count, 3);
    assert_eq!(page.nodes[0].id, "selected");
    assert_eq!(page.edges.len(), 0);
    assert!(page.has_more);
    assert_eq!(page.next_offset, Some(2));
}

#[test]
fn missing_jump_binding_is_rejected() {
    let mut invalid = snapshot();
    invalid.nodes[0].jumps[0].evidence_ref = None;
    assert!(correlation::page(invalid, 0, 50).is_err());
}

#[test]
fn graph_mcp_uses_generated_input_and_existing_result_projection() {
    let query = graph::mcp::query_request(&json!({"startIds":["ds:source:42"]})).unwrap();
    assert_eq!(query.max_depth, 3);
    assert_eq!(query.limit, 100);
    assert_eq!(query.edge_limit, 400);
    for value in [
        json!({}),
        json!({"startIds":[],"maxDepth":0}),
        json!({"startIds":[],"limit":0}),
        json!({"startIds":[],"edgeLimit":601}),
        json!({"startIds":[],"confidenceFloor":2}),
        json!({"startIds":[],"hostPath":"source.db"}),
    ] {
        assert!(graph::mcp::query_request(&value).is_err(), "{value}");
    }
    let value = graph::mcp::query_result(GraphQueryResult {
        nodes: vec![GraphNode {
            id: "ds:source:42".into(),
            case_id: "case".into(),
            node_type: NodeType::File,
            label: "file".into(),
            summary: String::new(),
            tags: vec![],
            created_at: "2026-12-08T00:00:00Z".into(),
        }],
        edges: vec![],
        node_count: 1,
        edge_count: 0,
        truncated: false,
        max_depth_reached: 0,
        data_source_ids: vec!["source".into()],
        projection_status: "ready".into(),
    })
    .unwrap();
    let decoded: graph_wire::GraphQueryResult =
        transport::proto_json::from_value("meow.graph.v1.GraphQueryResult", value).unwrap();
    assert_eq!(
        decoded.nodes[0].node_type,
        graph_wire::GraphNodeType::File as i32
    );
    assert_eq!(decoded.nodes[0].case_id, "case");
}

#[test]
fn graph_provenance_uses_the_existing_request_and_entries_message() {
    assert_eq!(
        graph::mcp::provenance_request("case", &json!({"edgeId":"ds:source:edge"})).unwrap(),
        "ds:source:edge"
    );
    assert!(
        graph::mcp::provenance_request("case", &json!({"edgeId":"edge","caseId":"other"})).is_err()
    );
    assert!(graph::mcp::provenance_request("case", &json!({"edgeId":""})).is_err());
    let value = graph::mcp::provenance_result(vec![GraphProvenanceEntry {
        edge_id: "ds:source:edge".into(),
        source_rule_id: Some("rule".into()),
        source_parser: Some("parser".into()),
        extraction_timestamp: None,
        parser_version: Some("1".into()),
    }])
    .unwrap();
    let decoded: graph_wire::GraphProvenanceEntries =
        transport::proto_json::from_value("meow.graph.v1.GraphProvenanceEntries", value).unwrap();
    assert_eq!(decoded.entries[0].edge_id, "ds:source:edge");
    assert_eq!(decoded.entries[0].source_parser.as_deref(), Some("parser"));
}
