use crate::migrations::runner::{run_migrations, MIGRATIONS};
use crate::repositories::structure_run_repo::{RunRegistration, StructureRunRepo};
use domain::structure::{RunKey, RunOwner, RunRequestEnvelope};

#[test]
fn larger_request_migration_preserves_run_relations_and_accepts_the_new_bound() {
    let connection = crate::CaseWriteSession::open_in_memory().unwrap();
    let boundary = MIGRATIONS
        .iter()
        .position(|(name, _)| *name == "0089_structure_run_request_capacity")
        .unwrap();
    run_migrations(
        crate::session::write_conn(&connection),
        &MIGRATIONS[..boundary],
    )
    .unwrap();
    crate::session::write_conn(&connection)
        .execute(
            "INSERT INTO cases(id,name) VALUES('capacity-case','Capacity')",
            [],
        )
        .unwrap();
    let owner = RunOwner {
        key: RunKey {
            case_id: "capacity-case".into(),
            run_id: "original".into(),
        },
        attempt_id: "attempt".into(),
        owner_id: "owner".into(),
    };
    let payload = serde_json::json!({"caseId": owner.key.case_id, "body": "original request"});
    let original = registration(owner, payload);
    StructureRunRepo::new(&connection)
        .create(&original)
        .unwrap();
    let rowid: i64 = crate::session::read_conn(&connection)
        .query_row("SELECT rowid FROM structure_runs", [], |row| row.get(0))
        .unwrap();
    let events: u64 = crate::session::read_conn(&connection)
        .query_row("SELECT COUNT(*) FROM structure_run_events", [], |row| {
            row.get(0)
        })
        .unwrap();
    run_migrations(crate::session::write_conn(&connection), MIGRATIONS).unwrap();
    let runs = StructureRunRepo::new(&connection);
    assert_eq!(
        runs.get(&original.owner.key).unwrap().unwrap().registration,
        original
    );
    assert_eq!(
        crate::session::read_conn(&connection)
            .query_row("SELECT rowid FROM structure_runs", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        rowid
    );
    assert_eq!(
        crate::session::read_conn(&connection)
            .query_row("SELECT COUNT(*) FROM structure_run_events", [], |row| row
                .get::<_, u64>(
                0
            ))
            .unwrap(),
        events
    );
    assert!(runs
        .get_attempt(&original.owner.key, &original.owner.attempt_id)
        .unwrap()
        .is_some());
    assert!(crate::session::write_conn(&connection)
        .execute("UPDATE structure_runs SET request_json='{}'", [])
        .is_err());
    assert_eq!(
        crate::session::read_conn(&connection)
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get::<_, u64>(0)
            })
            .unwrap(),
        0
    );
    assert_eq!(
        crate::session::read_conn(&connection)
            .query_row("PRAGMA foreign_keys", [], |row| row.get::<_, u64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        crate::session::read_conn(&connection)
            .query_row("PRAGMA legacy_alter_table", [], |row| row.get::<_, u64>(0))
            .unwrap(),
        0
    );
    let payload = serde_json::json!({"caseId": "capacity-case", "body": "actual persisted request body".repeat(12_000)});
    let mut next = original.owner.clone();
    next.key.run_id = "large".into();
    let large = registration(next, payload);
    assert!(serde_json::to_vec(&large.request.payload).unwrap().len() > 256 * 1024);
    runs.create(&large).unwrap();
    assert_eq!(
        runs.get(&large.owner.key).unwrap().unwrap().registration,
        large
    );
    assert_eq!(
        run_migrations(crate::session::write_conn(&connection), MIGRATIONS).unwrap(),
        0
    );
}

fn registration(owner: RunOwner, payload: serde_json::Value) -> RunRegistration {
    let digest =
        domain::structure::canonical_identity_digest("capacity-request-v1", &payload).unwrap();
    RunRegistration {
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
    }
}
