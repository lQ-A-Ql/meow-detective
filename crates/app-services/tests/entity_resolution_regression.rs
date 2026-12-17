mod entity_phase4_support;

use app_services::analysis::EntityMergeEngine;
use app_services::analysis::EntityRelationshipEngine;
use app_services::analysis::RelationshipType;
use domain::{EdgeType, NodeType};
use entity_phase4_support::{case_db, insert_graph_edge, insert_graph_node, CASE_ID};

#[test]
fn merge_canonicalizes_groups_and_sorts_sources() {
    let conn = case_db();
    insert_graph_node(
        &conn,
        "entity-b",
        NodeType::Entity,
        "Alice@Example.COM",
        &["entity", "person"],
    );
    insert_graph_node(
        &conn,
        "entity-a",
        NodeType::Entity,
        "mailto:alice@example.com",
        &["entity", "person"],
    );

    let resolved = EntityMergeEngine::merge_entities(&conn, CASE_ID).expect("merge");
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].canonical_value, "alice@example.com");
    assert_eq!(resolved[0].source_entities, vec!["entity-a", "entity-b"]);
    assert_eq!(resolved[0].confidence, 0.85);
}

#[test]
fn merge_keeps_distinct_values_and_types_separate() {
    let conn = case_db();
    for (id, label, entity_type) in [
        ("person-a", "user@example.com", "person"),
        ("account-a", "user@example.com", "account"),
        ("person-b", "other@example.com", "person"),
    ] {
        insert_graph_node(&conn, id, NodeType::Entity, label, &["entity", entity_type]);
    }
    let resolved = EntityMergeEngine::merge_entities(&conn, CASE_ID).expect("merge");
    assert_eq!(resolved.len(), 3);
    assert!(resolved.iter().all(|entity| entity.confidence == 0.70));
    assert_eq!(
        EntityMergeEngine::canonicalize_entity("sid:S-1-5-21-1", "account"),
        "s-1-5-21-1"
    );
}

#[test]
fn deduplication_repoints_edges_and_persists_resolution() {
    let mut conn = case_db();
    insert_graph_node(
        &conn,
        "entity-a",
        NodeType::Entity,
        "alice@example.com",
        &["entity", "person"],
    );
    insert_graph_node(
        &conn,
        "entity-b",
        NodeType::Entity,
        "Alice@Example.COM",
        &["entity", "person"],
    );
    insert_graph_node(&conn, "artifact-1", NodeType::Artifact, "mail", &[]);
    insert_graph_edge(
        &conn,
        "edge-a",
        "entity-a",
        "artifact-1",
        EdgeType::DerivesFrom,
    );
    insert_graph_edge(
        &conn,
        "edge-b",
        "entity-b",
        "artifact-1",
        EdgeType::DerivesFrom,
    );

    assert_eq!(
        EntityMergeEngine::deduplicate_entity_nodes(&mut conn, CASE_ID).expect("deduplicate"),
        1
    );
    let counts = persistence_sqlite::test_fixtures::entity_resolution_counts(&conn)
        .expect("count persisted resolution");
    assert_eq!(counts, (1, 1));
}

#[test]
fn relationship_inference_and_persistence_are_deterministic() {
    let mut conn = case_db();
    insert_graph_node(
        &conn,
        "entity-alice",
        NodeType::Entity,
        "alice@example.com",
        &["entity", "person"],
    );
    insert_graph_node(
        &conn,
        "entity-bob",
        NodeType::Entity,
        "bob@example.com",
        &["entity", "person"],
    );
    insert_graph_node(
        &conn,
        "email-1",
        NodeType::Artifact,
        "Email message",
        &["EmailMessage"],
    );
    insert_graph_edge(
        &conn,
        "edge-b",
        "entity-bob",
        "email-1",
        EdgeType::CorrelatesWith,
    );
    insert_graph_edge(
        &conn,
        "edge-a",
        "entity-alice",
        "email-1",
        EdgeType::CorrelatesWith,
    );

    let relationships =
        EntityRelationshipEngine::infer_relationships(&conn, CASE_ID).expect("infer");
    assert_eq!(relationships.len(), 1);
    assert_eq!(
        relationships[0].relationship_type,
        RelationshipType::CommunicatesWith
    );
    assert_eq!(relationships[0].evidence_edge_ids, vec!["edge-a", "edge-b"]);
    assert_eq!(
        EntityRelationshipEngine::persist_relationships(&mut conn, CASE_ID, &relationships)
            .expect("persist"),
        1
    );
}

#[test]
fn relationship_confidence_increases_with_independent_evidence() {
    let conn = case_db();
    insert_graph_node(
        &conn,
        "entity-a",
        NodeType::Entity,
        "a@example.com",
        &["entity", "person"],
    );
    insert_graph_node(
        &conn,
        "entity-b",
        NodeType::Entity,
        "b@example.com",
        &["entity", "person"],
    );
    for suffix in ["1", "2"] {
        let artifact = format!("email-{suffix}");
        insert_graph_node(
            &conn,
            &artifact,
            NodeType::Artifact,
            "Email",
            &["EmailMessage"],
        );
        insert_graph_edge(
            &conn,
            &format!("edge-a-{suffix}"),
            "entity-a",
            &artifact,
            EdgeType::CorrelatesWith,
        );
        insert_graph_edge(
            &conn,
            &format!("edge-b-{suffix}"),
            "entity-b",
            &artifact,
            EdgeType::CorrelatesWith,
        );
    }
    let relationships =
        EntityRelationshipEngine::infer_relationships(&conn, CASE_ID).expect("infer");
    assert_eq!(relationships.len(), 1);
    assert_eq!(relationships[0].confidence, 0.95);
    assert_eq!(relationships[0].evidence_edge_ids.len(), 4);
}

#[test]
fn relationship_inference_handles_empty_case() {
    let conn = case_db();
    assert!(
        EntityRelationshipEngine::infer_relationships(&conn, CASE_ID)
            .expect("infer empty case")
            .is_empty()
    );
}

#[test]
fn logged_in_and_executed_patterns_remain_available() {
    let conn = case_db();
    insert_graph_node(
        &conn,
        "entity-user",
        NodeType::Entity,
        "root",
        &["entity", "person"],
    );
    insert_graph_node(
        &conn,
        "entity-device",
        NodeType::Entity,
        "server-01",
        &["entity", "device"],
    );
    insert_graph_node(&conn, "wtmp-1", NodeType::Artifact, "wtmp", &["wtmp"]);
    insert_graph_node(&conn, "file-wtmp", NodeType::File, "/var/log/wtmp", &[]);
    insert_graph_edge(
        &conn,
        "edge-user-wtmp",
        "entity-user",
        "wtmp-1",
        EdgeType::DerivesFrom,
    );
    insert_graph_edge(
        &conn,
        "edge-wtmp-file",
        "wtmp-1",
        "file-wtmp",
        EdgeType::References,
    );
    insert_graph_edge(
        &conn,
        "edge-device-file",
        "entity-device",
        "file-wtmp",
        EdgeType::Contains,
    );
    insert_graph_node(
        &conn,
        "prefetch-1",
        NodeType::Artifact,
        "cmd.exe Prefetch",
        &["Prefetch"],
    );
    insert_graph_node(&conn, "file-cmd", NodeType::File, "cmd.exe", &[]);
    insert_graph_edge(
        &conn,
        "edge-user-prefetch",
        "entity-user",
        "prefetch-1",
        EdgeType::DerivesFrom,
    );
    insert_graph_edge(
        &conn,
        "edge-prefetch-file",
        "prefetch-1",
        "file-cmd",
        EdgeType::References,
    );

    let relationships =
        EntityRelationshipEngine::infer_relationships(&conn, CASE_ID).expect("infer");
    assert!(relationships
        .iter()
        .any(|item| item.relationship_type == RelationshipType::LoggedInto));
    assert!(relationships
        .iter()
        .any(|item| item.relationship_type == RelationshipType::Executed));
}
