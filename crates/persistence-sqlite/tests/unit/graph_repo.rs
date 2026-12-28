use super::{nodes::list_nodes_after_sql, Direction, GraphNodePageCursor, GraphRepo};
use crate::repositories::graph_repo::{FileTreeProjectionPage, FileTreeProjectionRecord};
use domain::{EdgeType, GraphEdge, GraphNode, NodeType};
use rusqlite::params;

fn setup() -> crate::CaseWriteSession {
    let session = crate::CaseWriteSession::open_in_memory().unwrap();
    session.run_migrations().unwrap();
    crate::session::write_conn(&session)
        .execute(
            "INSERT INTO cases (id, name, created_at, updated_at) VALUES ('case-1', 'Test', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    session
}

fn make_node(id: &str, node_type: NodeType, label: &str) -> GraphNode {
    GraphNode {
        id: id.to_string(),
        case_id: "case-1".to_string(),
        node_type,
        label: label.to_string(),
        summary: format!("Summary for {id}"),
        tags: vec!["test".to_string()],
        created_at: "2026-06-14T00:00:00Z".to_string(),
    }
}

fn make_edge(id: &str, source: &str, target: &str, edge_type: EdgeType) -> GraphEdge {
    GraphEdge {
        id: id.to_string(),
        case_id: "case-1".to_string(),
        source_id: source.to_string(),
        target_id: target.to_string(),
        edge_type,
        confidence: Some(0.95),
        provenance: None,
        created_at: "2026-06-14T00:00:00Z".to_string(),
    }
}

#[test]
fn invalid_graph_record_returns_a_database_error() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    crate::session::write_conn(&conn)
        .execute(
            "INSERT INTO graph_nodes(id, case_id, node_type, label, summary, tags, created_at)
         VALUES ('bad', 'case-1', 'file', 'bad', '', 'not-json', '2026-06-14T00:00:00Z')",
            [],
        )
        .unwrap();
    assert!(repo.get_node("bad").is_err());
}

#[test]
fn invalid_graph_edge_type_returns_a_database_error() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    repo.insert_nodes_batch(&[
        make_node("n1", NodeType::File, "a.exe"),
        make_node("n2", NodeType::Artifact, "LNK"),
    ])
    .unwrap();
    crate::session::write_conn(&conn)
        .execute(
            "INSERT INTO graph_edges(id, case_id, source_id, target_id, edge_type, created_at)
         VALUES ('bad-edge', 'case-1', 'n1', 'n2', 'fabricated', '2026-06-14T00:00:00Z')",
            [],
        )
        .unwrap();
    assert!(repo.find_edge_by_id("bad-edge").is_err());
}

#[test]
fn insert_and_get_node() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let node = make_node("n1", NodeType::File, "cmd.exe");
    let count = repo
        .insert_nodes_batch(std::slice::from_ref(&node))
        .unwrap();
    assert_eq!(count, 1);

    let fetched = repo.get_node("n1").unwrap().expect("node should exist");
    assert_eq!(fetched.id, "n1");
    assert_eq!(fetched.node_type, NodeType::File);
    assert_eq!(fetched.label, "cmd.exe");
    assert_eq!(fetched.tags, vec!["test"]);
}

#[test]
fn list_nodes_for_case_paginates_newest_first() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let mut older = make_node("n1", NodeType::File, "older.exe");
    older.created_at = "2026-06-14T00:00:00Z".to_string();
    let mut newer = make_node("n2", NodeType::Artifact, "newer");
    newer.created_at = "2026-06-15T00:00:00Z".to_string();
    repo.insert_nodes_batch(&[older, newer]).unwrap();

    let first_page = repo.list_nodes_for_case("case-1", 1, 0).unwrap();
    assert_eq!(first_page.len(), 1);
    assert_eq!(first_page[0].id, "n2");

    let second_page = repo.list_nodes_for_case("case-1", 1, 1).unwrap();
    assert_eq!(second_page.len(), 1);
    assert_eq!(second_page[0].id, "n1");
}

#[test]
fn entity_projection_query_applies_its_sql_limit() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    repo.insert_nodes_batch(&[
        make_node("entity-c", NodeType::Entity, "c"),
        make_node("entity-a", NodeType::Entity, "a"),
        make_node("entity-b", NodeType::Entity, "b"),
        make_node("file-a", NodeType::File, "file"),
    ])
    .unwrap();

    let nodes = repo
        .list_nodes_by_type_for_case_bounded("case-1", &NodeType::Entity, 2)
        .unwrap();
    assert_eq!(
        nodes.into_iter().map(|node| node.id).collect::<Vec<_>>(),
        vec!["entity-a", "entity-b"]
    );
}

#[test]
fn keyset_pagination_preserves_tie_order_without_duplicates() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let timestamp = "2026-06-15T00:00:00Z";
    let mut nodes = [
        make_node("node-c", NodeType::File, "c"),
        make_node("node-a", NodeType::File, "a"),
        make_node("node-b", NodeType::File, "b"),
    ];
    for node in &mut nodes {
        node.created_at = timestamp.to_string();
    }
    repo.insert_nodes_batch(&nodes).unwrap();

    let first = repo.list_nodes_for_case_after("case-1", 2, None).unwrap();
    let cursor = GraphNodePageCursor::from(first.last().unwrap());
    let second = repo
        .list_nodes_for_case_after("case-1", 2, Some(&cursor))
        .unwrap();

    assert_eq!(
        first
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        vec!["node-a", "node-b"]
    );
    assert_eq!(
        second
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        vec!["node-c"]
    );
}

#[test]
fn deep_keyset_seek_uses_composite_ordering_index() {
    const NODE_COUNT: usize = 10_000;
    const DEEP_OFFSET: usize = 9_000;
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let base = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap();
    let nodes = (0..NODE_COUNT)
        .map(|rank| {
            let mut node = make_node(
                &format!("node-{rank:05}"),
                NodeType::File,
                &format!("node-{rank:05}"),
            );
            node.created_at = (base + chrono::Duration::seconds(rank as i64)).to_rfc3339();
            node
        })
        .collect::<Vec<_>>();
    repo.insert_nodes_batch(&nodes).unwrap();

    let cursor_rank = NODE_COUNT - DEEP_OFFSET;
    let cursor = GraphNodePageCursor::from(&nodes[cursor_rank]);
    let page = repo
        .list_nodes_for_case_after("case-1", 25, Some(&cursor))
        .unwrap();
    let expected = (cursor_rank.saturating_sub(25)..cursor_rank)
        .rev()
        .map(|rank| format!("node-{rank:05}"))
        .collect::<Vec<_>>();
    assert_eq!(
        page.into_iter().map(|node| node.id).collect::<Vec<_>>(),
        expected
    );

    let sql = list_nodes_after_sql();
    assert!(!sql.to_ascii_uppercase().contains("OFFSET"));
    let explain = format!("EXPLAIN QUERY PLAN {sql}");
    let mut stmt = crate::session::read_conn(&conn).prepare(&explain).unwrap();
    let details = stmt
        .query_map(
            params!["case-1", cursor.created_at, cursor.id, 25_u32],
            |row| row.get::<_, String>(3),
        )
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(details.iter().any(|detail| {
        detail.contains("idx_graph_nodes_case_created_id") && detail.contains("created_at<?")
    }));
}

#[test]
fn insert_and_get_edge() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let n1 = make_node("n1", NodeType::File, "a.exe");
    let n2 = make_node("n2", NodeType::Artifact, "LNK");
    repo.insert_nodes_batch(&[n1, n2]).unwrap();

    let edge = make_edge("e1", "n1", "n2", EdgeType::References);
    let count = repo
        .insert_edges_batch(std::slice::from_ref(&edge))
        .unwrap();
    assert_eq!(count, 1);

    let neighbors = repo
        .get_neighbors_bounded("n1", &[], Direction::Outgoing, None, 10)
        .unwrap()
        .neighbors;
    assert_eq!(neighbors.len(), 1);
    assert_eq!(neighbors[0].0.id, "e1");
    assert_eq!(neighbors[0].1.id, "n2");
}

#[test]
fn neighbors_incoming() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let n1 = make_node("n1", NodeType::File, "a.exe");
    let n2 = make_node("n2", NodeType::File, "b.exe");
    repo.insert_nodes_batch(&[n1, n2]).unwrap();
    repo.insert_edges_batch(&[make_edge("e1", "n1", "n2", EdgeType::References)])
        .unwrap();

    let neighbors = repo
        .get_neighbors_bounded("n2", &[], Direction::Incoming, None, 10)
        .unwrap()
        .neighbors;
    assert_eq!(neighbors.len(), 1);
    assert_eq!(neighbors[0].0.id, "e1");
    assert_eq!(neighbors[0].1.id, "n1");
}

#[test]
fn neighbors_both() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let n1 = make_node("n1", NodeType::File, "a.exe");
    let n2 = make_node("n2", NodeType::File, "b.exe");
    let n3 = make_node("n3", NodeType::File, "c.exe");
    repo.insert_nodes_batch(&[n1, n2, n3]).unwrap();
    repo.insert_edges_batch(&[
        make_edge("e1", "n1", "n2", EdgeType::References),
        make_edge("e2", "n3", "n1", EdgeType::Contains),
    ])
    .unwrap();

    let neighbors = repo
        .get_neighbors_bounded("n1", &[], Direction::Both, None, 10)
        .unwrap()
        .neighbors;
    assert_eq!(neighbors.len(), 2);
}

#[test]
fn both_directions_deduplicate_loops_before_truncating_and_filter_confidence() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    repo.insert_nodes_batch(&[
        make_node("a", NodeType::File, "a"),
        make_node("b", NodeType::File, "b"),
    ])
    .unwrap();
    let mut weak = make_edge("01", "a", "b", EdgeType::References);
    weak.confidence = Some(0.1);
    repo.insert_edges_batch(&[
        weak,
        make_edge("02", "a", "a", EdgeType::Contains),
        make_edge("03", "b", "a", EdgeType::References),
        make_edge("04", "a", "b", EdgeType::Contains),
    ])
    .unwrap();
    let page = repo
        .get_neighbors_bounded("a", &[], Direction::Both, Some(0.5), 2)
        .unwrap();
    assert!(page.truncated);
    assert_eq!(
        page.neighbors
            .iter()
            .map(|(edge, _)| edge.id.as_str())
            .collect::<Vec<_>>(),
        ["02", "03"]
    );
    let page = repo
        .get_neighbors_bounded("a", &[EdgeType::Contains], Direction::Both, None, 2)
        .unwrap();
    assert!(!page.truncated);
    assert_eq!(page.neighbors.len(), 2);
}

#[test]
fn neighbors_filtered_by_edge_type() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let n1 = make_node("n1", NodeType::File, "a.exe");
    let n2 = make_node("n2", NodeType::File, "b.exe");
    let n3 = make_node("n3", NodeType::File, "c.exe");
    repo.insert_nodes_batch(&[n1, n2, n3]).unwrap();
    repo.insert_edges_batch(&[
        make_edge("e1", "n1", "n2", EdgeType::References),
        make_edge("e2", "n1", "n3", EdgeType::Contains),
    ])
    .unwrap();

    let refs = repo
        .get_neighbors_bounded("n1", &[EdgeType::References], Direction::Outgoing, None, 10)
        .unwrap()
        .neighbors;
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].1.id, "n2");
}

#[test]
fn snapshot_counts_by_type() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let nodes = vec![
        make_node("n1", NodeType::File, "a.exe"),
        make_node("n2", NodeType::File, "b.dll"),
        make_node("n3", NodeType::Artifact, "LNK-1"),
    ];
    repo.insert_nodes_batch(&nodes).unwrap();
    repo.insert_edges_batch(&[
        make_edge("e1", "n1", "n2", EdgeType::References),
        make_edge("e2", "n1", "n3", EdgeType::References),
    ])
    .unwrap();

    let snapshot = repo.get_snapshot("case-1").unwrap();
    assert_eq!(snapshot.total_nodes, 3);
    assert_eq!(snapshot.total_edges, 2);
    assert_eq!(snapshot.node_count_by_type.get("file"), Some(&2));
    assert_eq!(snapshot.node_count_by_type.get("artifact"), Some(&1));
    assert_eq!(snapshot.edge_count_by_type.get("references"), Some(&2));
}

#[test]
fn delete_case_graph_removes_all() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let nodes = vec![
        make_node("n1", NodeType::File, "a.exe"),
        make_node("n2", NodeType::File, "b.dll"),
    ];
    repo.insert_nodes_batch(&nodes).unwrap();
    repo.insert_edges_batch(&[make_edge("e1", "n1", "n2", EdgeType::References)])
        .unwrap();

    repo.delete_case_graph("case-1").unwrap();

    let snapshot = repo.get_snapshot("case-1").unwrap();
    assert_eq!(snapshot.total_nodes, 0);
    assert_eq!(snapshot.total_edges, 0);
}

#[test]
fn get_node_nonexistent_returns_none() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    let result = repo.get_node("no-such-node").unwrap();
    assert!(result.is_none());
}

#[test]
fn empty_batch_returns_zero() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    assert_eq!(repo.insert_nodes_batch(&[]).unwrap(), 0);
    assert_eq!(repo.insert_edges_batch(&[]).unwrap(), 0);
}

fn file_tree_page() -> FileTreeProjectionPage {
    FileTreeProjectionPage {
        records: vec![
            FileTreeProjectionRecord {
                id: "root".to_string(),
                parent_id: None,
                name: "Partition 1".to_string(),
                path: String::new(),
            },
            FileTreeProjectionRecord {
                id: "child".to_string(),
                parent_id: Some("root".to_string()),
                name: "passwd".to_string(),
                path: "etc/passwd".to_string(),
            },
        ],
        next_cursor: None,
    }
}

#[test]
fn project_file_tree_uses_source_rows_for_nodes_and_contains_edges() {
    let conn = setup();
    let repo = GraphRepo::new(&conn);
    crate::session::write_conn(&conn)
        .execute(
            "INSERT INTO data_sources (id, case_id, name, kind, source_path, imported_at)
         VALUES ('ds-1', 'case-1', 'source', 'raw', 'source.img', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    let mut pages = 0;

    let counts = repo
        .project_file_tree("ds-1", "2026-07-16T00:00:00Z", |cursor| {
            assert!(cursor.is_none());
            pages += 1;
            Ok(file_tree_page())
        })
        .unwrap();
    assert_eq!(pages, 1);
    assert_eq!(counts, (2, 1));

    let child = repo.get_node("child").unwrap().unwrap();
    assert_eq!(child.case_id, "case-1");
    assert_eq!(child.node_type, NodeType::File);
    assert_eq!(child.label, "passwd");
    assert_eq!(child.summary, "etc/passwd");

    let neighbors = repo
        .get_neighbors_bounded("root", &[EdgeType::Contains], Direction::Outgoing, None, 10)
        .unwrap()
        .neighbors;
    assert_eq!(neighbors.len(), 1);
    assert_eq!(neighbors[0].0.id, "contains:root:child");
    assert_eq!(neighbors[0].1.id, "child");
}
