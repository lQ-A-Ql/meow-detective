use super::*;
use super::{query::provenance_chain as get_provenance_chain, snapshot::get_graph_snapshot};
crate::native_source_test_support!();
use domain::graph_query::ListGraphNodesRequest;
use domain::{CaseId, CaseMeta, EdgeType, GraphEdge, GraphNode, NodeType};
use persistence_sqlite::repositories::{case_repo::CaseRepo, graph_repo::GraphRepo};
use rusqlite::Connection;

fn setup_case_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    persistence_sqlite::runner::run_all(&conn).unwrap();
    CaseRepo::new(&conn)
        .create(&CaseMeta {
            id: CaseId("case-1".to_string()),
            name: "Graph Test Case".to_string(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
    conn
}

fn make_node(id: &str, case_id: &str, node_type: NodeType, label: &str) -> GraphNode {
    GraphNode {
        id: id.to_string(),
        case_id: case_id.to_string(),
        node_type,
        label: label.to_string(),
        summary: format!("Summary for {id}"),
        tags: vec!["test".to_string()],
        created_at: "2026-06-14T00:00:00Z".to_string(),
    }
}

fn make_edge(
    id: &str,
    case_id: &str,
    source: &str,
    target: &str,
    edge_type: EdgeType,
) -> GraphEdge {
    GraphEdge {
        id: id.to_string(),
        case_id: case_id.to_string(),
        source_id: source.to_string(),
        target_id: target.to_string(),
        edge_type,
        confidence: Some(0.95),
        provenance: None,
        created_at: "2026-06-14T00:00:00Z".to_string(),
    }
}

#[test]
fn snapshot_empty_graph() {
    let conn = setup_case_db();
    let snapshot = get_graph_snapshot(&conn, "case-1").unwrap();
    assert_eq!(snapshot.total_nodes, 0);
    assert_eq!(snapshot.total_edges, 0);
    assert_eq!(snapshot.density, 0.0);
    assert_eq!(snapshot.largest_component_size, 0);
}

#[test]
fn snapshot_with_nodes_and_edges() {
    let conn = setup_case_db();
    let repo = GraphRepo::new(&conn);

    repo.insert_nodes_batch(&[
        make_node("n1", "case-1", NodeType::File, "a.exe"),
        make_node("n2", "case-1", NodeType::File, "b.dll"),
        make_node("n3", "case-1", NodeType::Artifact, "LNK-1"),
    ])
    .unwrap();
    repo.insert_edges_batch(&[
        make_edge("e1", "case-1", "n1", "n2", EdgeType::References),
        make_edge("e2", "case-1", "n1", "n3", EdgeType::References),
    ])
    .unwrap();

    let snapshot = get_graph_snapshot(&conn, "case-1").unwrap();
    assert_eq!(snapshot.total_nodes, 3);
    assert_eq!(snapshot.total_edges, 2);
    assert!(snapshot.density > 0.0);
    assert!(
        snapshot
            .node_count_by_type
            .get("file")
            .copied()
            .unwrap_or(0)
            >= 2
    );
}

#[test]
fn list_graph_nodes_returns_case_nodes() {
    let conn = setup_case_db();
    let repo = GraphRepo::new(&conn);

    repo.insert_nodes_batch(&[
        make_node("n1", "case-1", NodeType::File, "a.exe"),
        make_node("n2", "case-1", NodeType::Artifact, "LNK-1"),
    ])
    .unwrap();

    let nodes = list_graph_nodes(
        &conn,
        "case-1",
        ListGraphNodesRequest {
            limit: 10,
            offset: 0,
        },
    )
    .unwrap();

    assert_eq!(nodes.len(), 2);
    assert!(nodes.iter().any(|node| node.id == "n1"));
    assert!(nodes.iter().any(|node| node.id == "n2"));
}

#[test]
fn case_graph_single_node_lookup_rejects_unscoped_ids() {
    let tmp = tempfile::TempDir::new().unwrap();
    let conn = setup_case_db();

    let err = get_node_neighborhood_for_case(&conn, tmp.path(), "case-1", "n1", 1).unwrap_err();

    assert!(matches!(err, GraphServiceError::InvalidInput(_)));
    assert!(err.to_string().contains("ds:<dataSourceId>:<localId>"));
}

#[test]
fn case_graph_provenance_lookup_rejects_unscoped_ids() {
    let tmp = tempfile::TempDir::new().unwrap();
    let conn = setup_case_db();

    let err = get_provenance_chain_for_case(&conn, tmp.path(), "case-1", "e1").unwrap_err();

    assert!(matches!(err, GraphServiceError::InvalidInput(_)));
    assert!(err.to_string().contains("ds:<dataSourceId>:<localId>"));
}

#[test]
fn provenance_chain_without_provenance_metadata() {
    let conn = setup_case_db();
    let repo = GraphRepo::new(&conn);

    repo.insert_nodes_batch(&[
        make_node("n1", "case-1", NodeType::File, "a.exe"),
        make_node("n2", "case-1", NodeType::File, "b.dll"),
    ])
    .unwrap();
    repo.insert_edges_batch(&[make_edge("e1", "case-1", "n1", "n2", EdgeType::References)])
        .unwrap();

    let chain = get_provenance_chain(&conn, "e1").unwrap();
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].edge_id, "e1");
    assert!(chain[0].source_rule_id.is_none());
    assert!(chain[0].extraction_timestamp.is_none());
}

#[test]
fn provenance_chain_with_correlation_provenance() {
    let conn = setup_case_db();
    let repo = GraphRepo::new(&conn);

    repo.insert_nodes_batch(&[
        make_node("n1", "case-1", NodeType::File, "cmd.exe"),
        make_node("n2", "case-1", NodeType::Artifact, "LNK Artifact"),
    ])
    .unwrap();

    let provenance = serde_json::json!({
        "kind": "correlation_rule",
        "lead_id": "lead:rules:file-cmd",
        "match_signals": ["LNK 目标路径命中文件路径"],
        "families": ["LNK"]
    })
    .to_string();

    let mut edge = make_edge("e1", "case-1", "n2", "n1", EdgeType::CorrelatesWith);
    edge.provenance = Some(provenance);
    repo.insert_edges_batch(&[edge]).unwrap();

    let chain = get_provenance_chain(&conn, "e1").unwrap();
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].edge_id, "e1");
    assert!(chain[0].source_parser.is_none());
    assert!(chain[0].source_rule_id.is_none());
    assert!(chain[0].parser_version.is_none());
    let metadata = serde_json::json!({
        "source_parser": "lnk-parser",
        "parser_version": "2.0",
        "source_rule_id": "path-match",
        "extraction_timestamp": "2026-12-05T00:00:00Z",
    });
    conn.execute(
        "UPDATE graph_edges SET provenance=?1 WHERE id='e1'",
        [metadata.to_string()],
    )
    .unwrap();
    let persisted = get_provenance_chain(&conn, "e1").unwrap();
    assert_eq!(persisted[0].source_parser.as_deref(), Some("lnk-parser"));
    assert_eq!(persisted[0].parser_version.as_deref(), Some("2.0"));
    assert_eq!(persisted[0].source_rule_id.as_deref(), Some("path-match"));
    assert_eq!(
        persisted[0].extraction_timestamp.as_deref(),
        Some("2026-12-05T00:00:00Z")
    );
}

#[test]
fn provenance_without_parser_does_not_scan_source_artifacts() {
    let conn = test_support::NativeSourceFixture::new("source-1", "case-1");
    persistence_source::repositories::artifact_repo::ArtifactRepo::new(&conn)
        .insert_batch(
            &[domain::Artifact {
                id: domain::ArtifactId("artifact-1".into()),
                family: "LNK".into(),
                source_object_id: None,
                title: "Artifact".into(),
                summary: String::new(),
                extractor_id: Some("lnk".into()),
                extractor_version: Some("1".into()),
                confidence: None,
                source_attribution: None,
                created_at: chrono::Utc::now(),
                attrs: Default::default(),
            }],
            "case-1",
            "source-1",
        )
        .unwrap();
    conn.seal();
    let repo = GraphRepo::new(&conn);
    repo.insert_nodes_batch(&[
        make_node("n1", "case-1", NodeType::File, "file.txt"),
        make_node("n2", "case-1", NodeType::TimelineEvent, "Modified"),
    ])
    .unwrap();
    let mut edge = make_edge("e1", "case-1", "n2", "n1", EdgeType::References);
    edge.provenance = Some("timeline:FILE_MODIFIED".into());
    repo.insert_edges_batch(&[edge]).unwrap();

    persistence_source::fjall::instrumentation::enable();
    persistence_source::fjall::instrumentation::reset();
    let chain = get_provenance_chain(&conn, "e1").unwrap();
    assert_eq!(chain.len(), 1);
    assert!(chain[0].source_parser.is_none());
    assert_eq!(
        persistence_source::fjall::instrumentation::snapshot().scan_calls,
        0
    );
}

#[test]
fn provenance_rejects_corrupt_json_and_invalid_producer_fields() {
    let conn = setup_case_db();
    let repo = GraphRepo::new(&conn);
    repo.insert_nodes_batch(&[
        make_node("n1", "case-1", NodeType::File, "file"),
        make_node("n2", "case-1", NodeType::Artifact, "artifact"),
    ])
    .unwrap();
    repo.insert_edges_batch(&[make_edge(
        "edge",
        "case-1",
        "n1",
        "n2",
        EdgeType::References,
    )])
    .unwrap();
    for raw in ["{", r#"{"parser_version":5}"#, r#"{"schema_version":2}"#] {
        conn.execute(
            "UPDATE graph_edges SET provenance=?1 WHERE id='edge'",
            [raw],
        )
        .unwrap();
        assert!(matches!(
            get_provenance_chain(&conn, "edge"),
            Err(GraphServiceError::Provenance(_))
        ));
    }
}
