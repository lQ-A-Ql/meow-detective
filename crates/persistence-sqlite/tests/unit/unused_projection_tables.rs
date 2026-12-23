use super::super::{run_migrations, MIGRATIONS};
use rusqlite::Connection;

#[test]
fn retired_case_tables_disappear_without_losing_batch_status() {
    let old = Connection::open_in_memory().unwrap();
    old.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    let position = MIGRATIONS
        .iter()
        .position(|(name, _)| *name == "0107_retire_unused_projection_tables")
        .unwrap();
    run_migrations(&old, &MIGRATIONS[..position]).unwrap();
    old.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case','case');
         INSERT INTO batch_jobs(id,case_id,status) VALUES('batch','case','queued');
         INSERT INTO correlation_snapshots(case_id,snapshot_json,generated_at,artifact_hash)
             VALUES('case','{}','now','hash');",
    )
    .unwrap();
    assert_eq!(run_migrations(&old, &MIGRATIONS[..=position]).unwrap(), 1);
    let status: String = old
        .query_row(
            "SELECT status FROM batch_jobs WHERE id='batch'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "queued");
    let fresh = Connection::open_in_memory().unwrap();
    super::super::run_new_case(&fresh).unwrap();
    for connection in [&old, &fresh] {
        let remaining: i64 = connection.query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE type='table' AND name IN
             ('correlation_edges_cache','correlation_snapshots','batch_phases','batch_checkpoints')",
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!(remaining, 0);
        let foreign_key_errors: i64 = connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(foreign_key_errors, 0);
    }
}

#[test]
fn retire_provenance_assertions_preserves_analysis_links_and_drops_legacy_table() {
    let old = Connection::open_in_memory().unwrap();
    old.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    let position = MIGRATIONS
        .iter()
        .position(|(name, _)| *name == "0108_retire_provenance_assertions")
        .unwrap();
    run_migrations(&old, &MIGRATIONS[..position]).unwrap();
    old.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case','case');
         INSERT INTO data_sources(id,case_id,name,kind,source_path)
             VALUES('source','case','source','raw','s.raw');
         INSERT INTO storage_objects(id,case_id,object_kind,name)
             VALUES('obj','case','partition','p0');
         INSERT INTO provenance_assertions(
             id,case_id,subject_domain,subject_id,relation_kind,confidence,basis,parser,parser_version
         ) VALUES('a1','case','storage','obj','derived_from','candidate','basis','p','1');
         INSERT INTO analysis_object_links(
             analysis_object_id,analysis_kind,storage_object_id,relation_kind,provenance_assertion_id
         ) VALUES('file','file_entry','obj','stored_in','a1');
         INSERT INTO data_source_processing_phases(data_source_id,phase,version,input_fingerprint)
             VALUES('source','catalog',1,'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'),
                   ('source','artifacts',1,'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa');",
    )
    .unwrap();
    let rebuild = super::super::super::storage_rebuild::StorageRebuild::prepare(
        &old,
        "0108_retire_provenance_assertions",
    )
    .unwrap();
    assert_eq!(run_migrations(&old, &MIGRATIONS[..=position]).unwrap(), 1);
    rebuild.validate().unwrap();
    drop(rebuild);
    let fresh = Connection::open_in_memory().unwrap();
    super::super::run_new_case(&fresh).unwrap();
    let old_links: i64 = old
        .query_row("SELECT COUNT(*) FROM analysis_object_links", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(old_links, 1);
    let phases: Vec<String> = old
        .prepare("SELECT phase FROM data_source_processing_phases ORDER BY phase")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(phases, vec!["catalog"]);
    for connection in [&old, &fresh] {
        let provenance_table: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_schema WHERE type='table' AND name='provenance_assertions'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(provenance_table, 0);
        let legacy_column: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('analysis_object_links')
                 WHERE name='provenance_assertion_id'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(legacy_column, 0);
        let foreign_key_errors: i64 = connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(foreign_key_errors, 0);
    }
}
