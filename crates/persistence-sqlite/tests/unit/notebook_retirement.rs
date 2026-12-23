use super::{run_migrations, MIGRATIONS};
use rusqlite::{
    hooks::{AuthAction, AuthContext, Authorization},
    Connection,
};

#[path = "unused_projection_tables.rs"]
mod unused_projection_tables;

#[test]
fn retire_only_derived_cursor_state() {
    let conn = Connection::open_in_memory().unwrap();
    let (before, through) = migration_slices("0102_retire_notebook_query_state");
    run_migrations(&conn, before).unwrap();
    conn.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case','case');
         INSERT INTO notebook_entries(id,case_id,author,entry_type,title,created_at,updated_at)
             VALUES('note','case','examiner','finding','saved evidence','now','now');
         INSERT INTO evidence_citations(id,entry_id,target_kind,target_json,display_label,cited_at)
             VALUES('cite','note','entity','{}','saved citation','now');
         INSERT INTO investigation_steps(id,case_id,step_kind,timestamp)
             VALUES('before','case','search','2026-12-17T00:00:00Z');",
    )
    .unwrap();

    assert_eq!(run_migrations(&conn, through).unwrap(), 1);
    conn.execute_batch(
        "INSERT INTO cases(id,name) VALUES('new','new');
         INSERT INTO investigation_steps(id,case_id,step_kind,timestamp)
             VALUES('after','case','search','2026-12-17T00:00:01Z');",
    )
    .unwrap();
    let counts = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM notebook_entries),
                    (SELECT COUNT(*) FROM evidence_citations),
                    (SELECT COUNT(*) FROM investigation_steps),
                    (SELECT COUNT(*) FROM sqlite_master WHERE name = 'notebook_query_revisions')",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(counts, (1, 1, 2, 0));
}

#[test]
fn new_case_omits_retired_tables_without_touching_existing_cases() {
    let dir = tempfile::tempdir().unwrap();
    let existing_path = dir.path().join("existing.db");
    let existing = crate::CaseWriteSession::open_or_create(&existing_path).unwrap();
    existing.run_migrations().unwrap();
    let new_path = dir.path().join("new.db");
    let new_case = crate::CaseWriteSession::create_new_case(&new_path).unwrap();
    assert!(crate::CaseWriteSession::create_new_case(&existing_path).is_err());
    let table_count = |session: &crate::CaseWriteSession, table_names: &str| -> i64 {
        crate::session::read_conn(session)
            .query_row(
                &format!("SELECT COUNT(*) FROM main.sqlite_schema WHERE type='table' AND name IN ({table_names})"),
                [],
                |row| row.get(0),
            )
            .unwrap()
    };
    let retired = "'notebook_entries','evidence_citations','forensic_ledger_batches'";
    let active = "'audit_log','forensic_ledger','investigation_steps','entity_merge_log'";
    assert_eq!(table_count(&existing, retired), 3);
    assert_eq!(table_count(&new_case, retired), 0);
    assert_eq!(table_count(&new_case, active), 4);
    assert_eq!(
        new_case.current_schema_version().unwrap().as_deref(),
        Some(super::latest_version())
    );
}

#[test]
fn fresh_case_records_all_migrations_without_creating_retired_tables() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    conn.authorizer(Some(|context: AuthContext<'_>| match context.action {
        AuthAction::CreateTable {
            table_name:
                "notebook_entries"
                | "evidence_citations"
                | "notebook_query_revisions"
                | "forensic_ledger_batches"
                | "provenance_assertions",
        } => Authorization::Deny,
        _ => Authorization::Allow,
    }))
    .unwrap();
    assert_eq!(
        super::run_new_case(&conn).unwrap() as usize,
        super::MIGRATION_COUNT
    );
    let mut query = conn
        .prepare("SELECT name FROM schema_migrations ORDER BY id")
        .unwrap();
    let recorded = query
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(
        recorded,
        MIGRATIONS.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
    assert_eq!(super::run_all(&conn).unwrap(), 0);
    assert_eq!(
        super::current_version(&conn).unwrap().as_deref(),
        Some(super::latest_version())
    );
    let investigation_indexes: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE type='index'
             AND tbl_name='investigation_steps' AND name LIKE 'idx_%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(investigation_indexes, 4);
    let foreign_key_errors: usize = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(foreign_key_errors, 0);

    // The public file constructor must execute the same DDL as the run
    // whose authorizer rejected even temporary creation of retired tables.
    let dir = tempfile::tempdir().unwrap();
    let new_case = crate::CaseWriteSession::create_new_case(&dir.path().join("new.db")).unwrap();
    let schema_cookie = |db: &Connection| -> i64 {
        db.query_row("PRAGMA schema_version", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(
        schema_cookie(crate::session::read_conn(&new_case)),
        schema_cookie(&conn)
    );
}

type Migration = (&'static str, &'static str);

fn migration_slices(name: &str) -> (&'static [Migration], &'static [Migration]) {
    let position = MIGRATIONS
        .iter()
        .position(|(migration, _)| *migration == name)
        .expect("migration registered");
    (&MIGRATIONS[..position], &MIGRATIONS[..=position])
}

#[test]
fn retire_write_only_projections_preserves_checkpoints() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    let (before, through) = migration_slices("0103_retire_write_only_projections");
    run_migrations(&conn, before).unwrap();
    conn.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case','case');
         INSERT INTO data_sources(id,case_id,name,kind,source_path)
             VALUES('source','case','source','logicalDirectory','example');
         INSERT INTO content_index_checkpoints
             (fingerprint,data_source_id,source_revision,after_id,summary_json,build_id,index_generation,index_opstamp)
             VALUES('key','source','revision','file','{}','build','generation',17);
         INSERT INTO content_index_entries(fingerprint,file_id,status)
             VALUES('key','file','indexed');",
    )
    .unwrap();

    assert_eq!(run_migrations(&conn, through).unwrap(), 1);
    let derived_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table'
             AND name IN ('content_index_entries','structure_run_capability_roles')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(derived_tables, 0);
    let checkpoint = crate::repositories::ContentIndexRepo::<crate::ReadOnly>::from_conn(&conn)
        .checkpoint("key")
        .unwrap()
        .unwrap();
    assert_eq!(checkpoint.after_id, "file");
    assert_eq!(checkpoint.summary_json, "{}");
    assert_eq!(checkpoint.build_id.as_deref(), Some("build"));
    assert_eq!(checkpoint.index_generation.as_deref(), Some("generation"));
    assert_eq!(checkpoint.index_opstamp, 17);
    assert!(!checkpoint.published && !checkpoint.sealed);
    let live_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table'
             AND name IN ('structure_run_capabilities','structure_run_activity_checkpoints')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(live_tables, 2);
}
