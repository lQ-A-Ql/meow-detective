#[path = "support/evidence_case.rs"]
mod fixture;

use std::sync::atomic::AtomicBool;

use app_services::graph as graph_service;
use app_services::graph::GraphServiceError;
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, GraphNode, NodeType};
use persistence_source::repositories::GraphRepo;
use persistence_source::runtime::StorageRuntimeError;
use persistence_source::store::PersistMode;
use persistence_source::test_fixtures::KeyPart;
use persistence_source::test_fixtures::KeyspaceName;
use persistence_source::test_fixtures::VersionedEnvelope;
use persistence_source::test_fixtures::WriteAction;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseWriteAccess;

#[test]
fn scoped_lookup_distinguishes_equal_local_ids_without_opening_unrelated_sources() {
    let case = fixture::EvidenceCase::new();
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<()> {
            for (source_id, label, node_type) in [
                ("source-a", "Entity A", NodeType::Entity),
                ("source-b", "Lead B", NodeType::Lead),
            ] {
                let source = source(&case, connection, source_id);
                GraphRepo::new(&source)
                    .insert_nodes_batch(&[node(&case.active.meta.id.0, "42", label, node_type)])
                    .unwrap();
            }
            register_unavailable_source(&case, connection);
            for (source_id, label, node_type) in [
                ("source-a", "Entity A", NodeType::Entity),
                ("source-b", "Lead B", NodeType::Lead),
            ] {
                let id = format!("ds:{source_id}:42");
                let found = graph_service::get_graph_node_for_case_read_only(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id.0,
                    &id,
                )
                .unwrap()
                .unwrap();
                assert_eq!(found.id, id);
                assert_eq!(found.label, label);
                assert_eq!(found.node_type, node_type);
                assert_eq!(found.case_id, case.active.meta.id.0);
            }
            assert!(graph_service::get_graph_node_for_case_read_only(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                "ds:source-a:missing",
            )
            .unwrap()
            .is_none());
            assert!(!case.active.case_root.join("indexes/case-graph.db").exists());
            Ok(())
        })
        .unwrap();
}

#[test]
fn scoped_lookup_rejects_wrong_case_and_foreign_stored_node() {
    let case = fixture::EvidenceCase::new();
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<()> {
            let source = source(&case, connection, "source-a");
            GraphRepo::new(&source)
                .insert_nodes_batch(&[node("other-case", "42", "Foreign entity", NodeType::Entity)])
                .unwrap();
            let wrong_case = graph_service::get_graph_node_for_case_read_only(
                connection,
                &case.active.case_root,
                "other-case",
                "ds:source-a:42",
            )
            .unwrap_err();
            assert!(matches!(wrong_case, GraphServiceError::NotFound(_)));
            let wrong_node = graph_service::get_graph_node_for_case_read_only(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                "ds:source-a:42",
            )
            .unwrap_err();
            assert!(matches!(wrong_node, GraphServiceError::InvalidInput(_)));
            Ok(())
        })
        .unwrap();
}

#[test]
fn scoped_lookup_requires_a_complete_source_projection() {
    let case = fixture::EvidenceCase::new();
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<()> {
            let source = source(&case, connection, "source-a");
            GraphRepo::new(&source)
                .insert_nodes_batch(&[node(
                    &case.active.meta.id.0,
                    "42",
                    "Unpublished entity",
                    NodeType::Entity,
                )])
                .unwrap();
            let store =
                persistence_source::runtime::require_source_store_for_write(&source).unwrap();
            let key = persistence_source::test_fixtures::encode_key(
                "projection",
                &[KeyPart::Text("source-a".into())],
            )
            .unwrap();
            store
                .database()
                .write_batch(
                    &[WriteAction::Delete {
                        keyspace: KeyspaceName::Meta,
                        key: key.clone(),
                    }],
                    PersistMode::SyncAll,
                )
                .unwrap();
            let missing = graph_service::get_graph_node_for_case_read_only(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                "ds:source-a:42",
            )
            .unwrap_err();
            assert!(matches!(
                missing,
                GraphServiceError::Storage(StorageRuntimeError::SourceNotReady(source))
                    if source == "source-a"
            ));
            let marker = VersionedEnvelope::new(
                "source_projection_building",
                1,
                "projection:source-a",
                "source-a",
                1,
                b"source-a".to_vec(),
            );
            store
                .write_envelope(KeyspaceName::Meta, key, &marker, PersistMode::SyncAll)
                .unwrap();
            let error = graph_service::get_graph_node_for_case_read_only(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                "ds:source-a:42",
            )
            .unwrap_err();
            assert!(matches!(
                error,
                GraphServiceError::Storage(StorageRuntimeError::SourceNotReady(source))
                    if source == "source-a"
            ));
            Ok(())
        })
        .unwrap();
}

#[test]
fn case_entity_lookup_requires_the_current_published_overlay() {
    let case = fixture::EvidenceCase::new();
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<()> {
            for source_id in ["source-a", "source-b"] {
                let source = source(&case, connection, source_id);
                GraphRepo::new(&source)
                    .insert_nodes_batch(&[node(
                        &case.active.meta.id.0,
                        "42",
                        "analyst@example.com",
                        NodeType::Entity,
                    )])
                    .unwrap();
            }
            let missing = graph_service::get_graph_node_for_case_read_only(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                "case:entity:missing",
            )
            .unwrap_err();
            assert!(matches!(missing, GraphServiceError::NotFound(_)));
            assert!(!case.active.case_root.join("indexes/case-graph.db").exists());
            app_services::cases::rebuild_case_projections(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                &AtomicBool::new(false),
            )
            .unwrap();
            let snapshot = graph_service::get_graph_snapshot_for_case_read_only(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
            )
            .unwrap();
            assert_eq!(snapshot.seed_ids.len(), 1);
            let id = &snapshot.seed_ids[0];
            let found = graph_service::get_graph_node_for_case_read_only(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                id,
            )
            .unwrap()
            .unwrap();
            assert_eq!(&found.id, id);
            assert_eq!(found.node_type, NodeType::Entity);
            assert_eq!(found.case_id, case.active.meta.id.0);
            let foreign_case = graph_service::get_graph_node_for_case_read_only(
                connection,
                &case.active.case_root,
                "other-case",
                id,
            )
            .unwrap_err();
            assert!(matches!(foreign_case, GraphServiceError::NotFound(_)));
            let source = persistence_source::SourceWriteSession::open_or_create(
                &case.active.case_root,
                &DataSourceId("source-a".into()),
            )
            .unwrap();
            GraphRepo::new(&source)
                .insert_nodes_batch(&[node(
                    &case.active.meta.id.0,
                    "new-node",
                    "new entity",
                    NodeType::Entity,
                )])
                .unwrap();
            let stale = graph_service::get_graph_node_for_case_read_only(
                connection,
                &case.active.case_root,
                &case.active.meta.id.0,
                id,
            )
            .unwrap_err();
            assert!(matches!(stale, GraphServiceError::NotFound(_)));
            Ok(())
        })
        .unwrap();
}

fn source(
    case: &fixture::EvidenceCase,
    connection: &(impl CaseWriteAccess + ?Sized),
    source_id: &str,
) -> persistence_source::SourceWriteSession {
    let path = case.temp.path().join(source_id);
    std::fs::create_dir(&path).unwrap();
    case.source(
        connection,
        source_id,
        &path,
        DataSourceKind::LogicalDirectory,
    )
}

fn node(case_id: &str, id: &str, label: &str, node_type: NodeType) -> GraphNode {
    GraphNode {
        id: id.into(),
        case_id: case_id.into(),
        node_type,
        label: label.into(),
        summary: String::new(),
        tags: vec!["entity".into(), "email".into()],
        created_at: "2026-12-07T00:00:00Z".into(),
    }
}

fn register_unavailable_source(
    case: &fixture::EvidenceCase,
    connection: &(impl CaseWriteAccess + ?Sized),
) {
    let source = DataSource {
        id: DataSourceId("unavailable".into()),
        name: "Unavailable source".into(),
        source_path: case.temp.path().join("unavailable"),
        kind: DataSourceKind::LogicalDirectory,
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage =
        persistence_source::control::source_storage("unavailable", Some("windows"), None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(connection)
        .insert_with_storage(&case.active.meta.id, &source, &storage)
        .unwrap();
}
