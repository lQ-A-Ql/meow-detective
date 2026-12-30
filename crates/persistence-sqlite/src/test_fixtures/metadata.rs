//! Named metadata fixtures for schema, immutability, and corrupt-ancestry contracts.

use crate::{
    repositories::processing_phase_repo::ProcessingPhase, CaseReadAccess, CaseWriteAccess, DbResult,
};
use domain::DataSourceId;
use rusqlite::params;

/// Set an index path verbatim, including invalid paths used by rejection fixtures.
pub fn set_source_index_path(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
    path: Option<&str>,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE data_sources SET index_rel_path=?1 WHERE id=?2",
        params![path, source_id.0],
    )?;
    Ok(())
}

/// Set the persisted platform marker used to test platform-specific read boundaries.
pub fn set_source_platform(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
    platform: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE data_sources SET platform=?1 WHERE id=?2",
        params![platform, source_id.0],
    )?;
    Ok(())
}

/// Set a source kind verbatim to exercise rejection after capture identity is frozen.
pub fn set_source_kind(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
    kind: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE data_sources SET kind=?1 WHERE id=?2",
        params![kind, source_id.0],
    )?;
    Ok(())
}

/// Remove the source schema marker to exercise rejection of incomplete source metadata.
pub fn clear_source_schema_version(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE data_sources SET schema_version=NULL WHERE id=?1",
        [&source_id.0],
    )?;
    Ok(())
}

/// Return the registered source-capability table names for the migration contract.
pub fn source_capability_tables(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<Vec<String>> {
    let mut statement = crate::session::read_conn(session).prepare(
        "SELECT name FROM sqlite_master WHERE type='table' AND name='source_capability'",
    )?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Return the exact restore-intent columns to detect accidental key-material storage.
pub fn bitlocker_restore_intent_columns(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Vec<String>> {
    let mut statement = crate::session::read_conn(session)
        .prepare("SELECT name FROM pragma_table_info('bitlocker_restore_intents')")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Count restore intents after a registered source is deleted.
pub fn bitlocker_restore_intent_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM bitlocker_restore_intents",
        [],
        |row| row.get(0),
    )?)
}

/// Count retained dependency edges after a case is deleted.
pub fn structure_view_input_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM structure_view_inputs",
        [],
        |row| row.get(0),
    )?)
}

/// Inspect the foreign-key setting required by version-retirement contracts.
pub fn foreign_keys_enabled(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<bool> {
    Ok(
        crate::session::read_conn(session)
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))?,
    )
}

/// Attempt to replace immutable source-revision content and return the trigger error.
pub fn attempt_source_revision_content_update(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("UPDATE source_revisions SET content_json='{}'", [])?;
    Ok(())
}

/// Attempt to change an immutable storage-object adapter version.
pub fn attempt_storage_object_adapter_update(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE storage_object_versions SET adapter_version='changed'",
        [],
    )?;
    Ok(())
}

/// Delete just the source row to exercise foreign keys and database-owned retirement.
pub fn delete_source_record(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &str,
) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("DELETE FROM data_sources WHERE id = ?1", [source_id])?;
    Ok(())
}

/// Persist a dependency edge without application validation to exercise corrupt graphs.
pub fn insert_unchecked_structure_view_input(
    session: &(impl CaseWriteAccess + ?Sized),
    derived_source_id: &str,
    parent_source_id: &str,
    parent_revision: u64,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "INSERT INTO structure_view_inputs(case_id,derived_source_id,input_ordinal,parent_source_id,parent_revision,state)
         SELECT (SELECT case_id FROM data_sources WHERE id=?1),?1,
           COALESCE(MAX(input_ordinal)+1,0),?2,?3,'BOUND' FROM structure_view_inputs WHERE derived_source_id=?1",
        params![derived_source_id, parent_source_id, parent_revision],
    )?;
    Ok(())
}

/// Remove one corrupt dependency edge when testing graph resource-limit recovery.
pub fn delete_structure_view_input(
    session: &(impl CaseWriteAccess + ?Sized),
    derived_source_id: &str,
    parent_source_id: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "DELETE FROM structure_view_inputs WHERE derived_source_id=?1 AND parent_source_id=?2",
        params![derived_source_id, parent_source_id],
    )?;
    Ok(())
}

/// Return a catalog handoff to prepared state for publication-recovery fixtures.
pub fn prepare_native_catalog_handoff(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
) -> DbResult<usize> {
    Ok(crate::session::write_conn(session).execute(
        "UPDATE structure_source_catalog_handoffs SET status='prepared' WHERE data_source_id=?1",
        [&source_id.0],
    )?)
}

/// Expire both heartbeat and lease timestamps for processing-phase refresh fixtures.
pub fn expire_processing_phase_lease(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
    phase: ProcessingPhase,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE data_source_processing_phases
         SET heartbeat_at='2000-01-01 00:00:00', lease_expires_at='2000-01-01 00:00:01'
         WHERE data_source_id=?1 AND phase=?2",
        params![source_id.0, phase.as_str()],
    )?;
    Ok(())
}

/// Insert a source with the explicit storage metadata required by catalog publications.
pub fn insert_catalog_publication_source(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    source_id: &str,
    schema_version: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "INSERT INTO data_sources (
            id, case_id, name, kind, source_path, storage_model,
            source_db_rel_path, platform, import_state, schema_version
         ) VALUES (
            ?1, ?2, 'source', 'ceph_rbd',
            'ceph-rbd://cluster/image', 'source_db',
            ?3, 'linux', 'pending', ?4
         )",
        params![
            source_id,
            case_id,
            format!("sources/{source_id}/source.db"),
            schema_version,
        ],
    )?;
    Ok(())
}
