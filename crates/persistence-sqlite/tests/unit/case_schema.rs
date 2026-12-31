use super::{run_all, MIGRATIONS};
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

#[path = "lineage_reference_binding.rs"]
mod lineage_reference_binding;

#[path = "case_write_benchmark.rs"]
mod case_write_benchmark;

#[test]
fn case_initialization_keeps_foreign_keys_enabled_and_creates_only_active_tables() {
    let mut conn = crate::connection::open_in_memory().unwrap();
    conn.authorizer(Some(|context: AuthContext<'_>| match context.action {
        AuthAction::DropTable { .. }
        | AuthAction::DropTrigger { .. }
        | AuthAction::AlterTable { .. }
        | AuthAction::Pragma {
            pragma_name: "foreign_keys",
            pragma_value: Some(_),
        }
        | AuthAction::CreateTable {
            table_name:
                "notebook_entries"
                | "evidence_citations"
                | "notebook_query_revisions"
                | "forensic_ledger_batches"
                | "provenance_assertions"
                | "content_index_entries"
                | "structure_run_capability_roles"
                | "correlation_edges_cache"
                | "correlation_snapshots"
                | "batch_phases"
                | "batch_checkpoints",
        } => Authorization::Deny,
        _ => Authorization::Allow,
    }))
    .unwrap();
    assert_eq!(run_all(&conn).unwrap() as usize, MIGRATIONS.len());
    let recorded = conn
        .prepare("SELECT name FROM schema_migrations ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(
        recorded,
        MIGRATIONS.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
    assert_eq!(run_all(&conn).unwrap(), 0);
    assert_eq!(
        conn.query_row("PRAGMA foreign_keys", [], |row| row.get::<_, u64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get::<_, u64>(0)
        })
        .unwrap(),
        0
    );
}

#[test]
fn file_and_memory_sessions_create_the_same_case_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("case.db");
    let file = crate::CaseWriteSession::create_new_case(&path).unwrap();
    assert!(crate::CaseWriteSession::create_new_case(&path).is_err());
    let memory = crate::CaseWriteSession::open_in_memory().unwrap();
    memory.run_migrations().unwrap();
    let schema = |session: &crate::CaseWriteSession| {
        crate::session::read_conn(session)
            .prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY type,name")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    assert_eq!(schema(&file), schema(&memory));
    assert_eq!(
        file.current_schema_version().unwrap().as_deref(),
        Some(super::latest_version())
    );
}

#[test]
fn case_schema_owns_source_revisions_and_keeps_publication_links_separate() {
    let conn = crate::connection::open_in_memory().unwrap();
    run_all(&conn).unwrap();
    for table in [
        "source_revisions",
        "structure_view_inputs",
        "storage_object_versions",
        "structure_observations",
        "structure_view_attempts",
        "storage_member_facts",
        "storage_inventory",
        "topology_snapshots",
    ] {
        let references: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_list(?1)
                 WHERE \"table\"='data_sources' AND on_delete='CASCADE')",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!references, "{table}");
    }
    conn.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case','Case');
         INSERT INTO storage_objects(id,case_id,object_kind,name)
             VALUES('pv','case','lvm_physical_volume','PV'),('vg','case','volume_group','VG');
         INSERT INTO storage_relations(source_object_id,target_object_id,relation_kind)
             VALUES('vg','pv','contains');
         INSERT INTO analysis_object_links(analysis_object_id,analysis_kind,storage_object_id,relation_kind)
             VALUES('file','file_entry','pv','stored_in');",
    )
    .unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM analysis_object_links l JOIN storage_relations r
             ON r.target_object_id=l.storage_object_id WHERE r.source_object_id='vg'",
            [],
            |row| row.get::<_, u64>(0)
        )
        .unwrap(),
        1
    );
}

#[test]
fn large_structure_request_round_trips_with_its_owner() {
    use crate::repositories::structure_run_repo::{RunRegistration, StructureRunRepo};
    use domain::structure::{RunKey, RunOwner, RunRequestEnvelope};

    let connection = crate::CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    crate::session::write_conn(&connection)
        .execute(
            "INSERT INTO cases(id,name) VALUES('capacity-case','Capacity')",
            [],
        )
        .unwrap();
    let owner = RunOwner {
        key: RunKey {
            case_id: "capacity-case".into(),
            run_id: "large".into(),
        },
        attempt_id: "attempt".into(),
        owner_id: "owner".into(),
    };
    let payload = serde_json::json!({"caseId": owner.key.case_id, "body": "persisted request body".repeat(32_000)});
    let digest =
        domain::structure::canonical_identity_digest("capacity-request-v1", &payload).unwrap();
    let registration = RunRegistration {
        client_request_key: owner.key.run_id.clone(),
        request: RunRequestEnvelope::from_json(
            "capacity-request-v1",
            digest,
            &serde_json::to_string(&payload).unwrap(),
        )
        .unwrap(),
        owner,
        engine_version: "test".into(),
        policy_version: "test".into(),
        job_id: None,
    };
    let runs = StructureRunRepo::new(&connection);
    runs.create(&registration).unwrap();
    assert_eq!(
        runs.get(&registration.owner.key)
            .unwrap()
            .unwrap()
            .registration,
        registration
    );
}
