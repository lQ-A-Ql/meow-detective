use crate::{CaseReadAccess, CaseWriteAccess, CaseWriteSession, DbError, DbResult};
use rusqlite::params;

/// Build the exact pre-projection import-set schema and rows used for upgrade checks.
pub fn install_legacy_import_set_projection(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    for sql in [
        include_str!("../../migrations/scripts/0001_cases.sql"),
        include_str!("../../migrations/scripts/0002_data_sources.sql"),
        include_str!("../../migrations/scripts/0052_linux_import_sets.sql"),
        include_str!("../../migrations/scripts/0057_import_set_member_metadata_ready.sql"),
    ] {
        conn.execute_batch(sql)?;
    }
    conn.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case','Upgrade');
         INSERT INTO data_sources(id,case_id,name,kind,source_path)
         VALUES('source','case','Registered source','raw','registered-source');
         INSERT INTO linux_import_sets(
             id,case_id,name,root_path,import_state,member_count,ready_count,failed_count,last_error,
             created_at,updated_at
         ) VALUES('set','case','Evidence set','registered-set','failed',2,1,1,'typed failure','created','updated');
         INSERT INTO linux_import_set_members VALUES
             ('set',0,'registered-source','raw','source','ready_metadata',NULL),
             ('set',1,'unavailable-source','raw',NULL,'failed','typed failure');",
    )?;
    Ok(())
}

pub fn apply_import_set_run_state_projection(session: &mut CaseWriteSession) -> DbResult<()> {
    session.with_immediate_tx(|tx| -> DbResult<()> {
        crate::session::write_conn(tx).execute_batch(include_str!(
            "../../migrations/scripts/0086_linux_import_set_run_state.sql"
        ))?;
        Ok(())
    })
}

pub fn import_set_projection_metadata(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(String, u32, u32, String, String)> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT import_state,ready_count,failed_count,created_at,updated_at
         FROM linux_import_sets WHERE id='set'",
        [],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        },
    )?)
}

pub fn foreign_key_violation_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM pragma_foreign_key_check",
        [],
        |row| row.get(0),
    )?)
}

pub fn delete_projection_registered_source(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("DELETE FROM data_sources WHERE id='source'", [])?;
    Ok(())
}

pub fn delete_projection_import_set(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("DELETE FROM linux_import_sets WHERE id='set'", [])?;
    Ok(())
}

/// Retain migration-count assertions while exposing no migration SQL or connection.
pub fn run_remaining_case_migrations(session: &CaseWriteSession) -> DbResult<u32> {
    crate::runner::run_all(crate::session::write_conn(session))
}

pub fn prepare_nested_copy_source_migration(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<u32> {
    let conn = crate::session::write_conn(session);
    let index = crate::runner::MIGRATIONS
        .iter()
        .position(|m| m.0 == "0069_nested_range_sources")
        .unwrap();
    crate::runner::run_migrations(conn, &crate::runner::MIGRATIONS[..index])?;
    conn.execute_batch(
        "INSERT INTO cases (id, name) VALUES ('case', 'Case');
         INSERT INTO data_sources (id, case_id, name, kind, source_path, profile) VALUES
            ('parent', 'case', 'Parent', 'raw', 'parent.raw', NULL),
            ('nested', 'case', 'Nested', 'raw', 'derived/nested-evidence/nested.vhd', 'nested_vhd'),
            ('unrelated', 'case', 'Unrelated', 'raw', 'other.raw', NULL);
         INSERT INTO nested_evidence_lineage
            (parent_data_source_id, nested_file_path, derived_data_source_id, offset, length, probe_kind)
         VALUES ('parent', 'child.vhd', 'nested', 0, 1024, 'vhd-fixed');",
    )?;
    Ok((crate::runner::MIGRATION_COUNT - index) as u32)
}

pub fn install_legacy_lineage_roundtrip_schema(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch(
        "CREATE TABLE data_sources (id TEXT PRIMARY KEY, case_id TEXT, name TEXT, kind TEXT,
             source_path TEXT, imported_at TEXT);",
    )?;
    install_unchecked_nested_lineage_schema(session)
}

pub fn install_unchecked_nested_lineage_schema(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch(
        "CREATE TABLE nested_evidence_lineage (
             parent_data_source_id TEXT NOT NULL, nested_file_path TEXT NOT NULL,
             parent_file_id TEXT, derived_data_source_id TEXT, offset INTEGER NOT NULL,
             length INTEGER NOT NULL, probe_kind TEXT NOT NULL,
             PRIMARY KEY(parent_data_source_id,nested_file_path));",
    )?;
    Ok(())
}

pub fn seed_negative_nested_range(
    session: &(impl CaseWriteAccess + ?Sized),
    offset: i64,
    length: i64,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "INSERT OR REPLACE INTO nested_evidence_lineage(
             parent_data_source_id,nested_file_path,parent_file_id,derived_data_source_id,
             offset,length,probe_kind
         ) VALUES ('parent','disk.vhd',NULL,NULL,?1,?2,'vhd-fixed')",
        params![offset, length],
    )?;
    Ok(())
}

pub fn negative_nested_range_conversion_column(error: &DbError) -> Option<usize> {
    match error {
        DbError::Sqlite(rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Integer,
            source,
        )) if source.is::<std::num::TryFromIntError>() => Some(*column),
        _ => None,
    }
}
