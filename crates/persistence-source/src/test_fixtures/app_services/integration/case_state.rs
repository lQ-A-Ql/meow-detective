//! Named source schema and lifecycle fixtures.

use crate::{SourceReadAccess, SourceWriteAccess};
use persistence_sqlite::DbResult;

pub fn remove_latest_source_migration(session: &impl SourceWriteAccess) -> DbResult<usize> {
    Ok(crate::session::write_conn(session).execute(
        "DELETE FROM schema_migrations WHERE name=?1",
        [crate::migrations::runner::latest_source_version()],
    )?)
}

pub fn remove_finalized_marker(session: &impl SourceWriteAccess) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "DELETE FROM source_meta WHERE key='source.build.finalized'",
        [],
    )?;
    Ok(())
}

pub fn ordinary_detail_table_count(session: &impl SourceReadAccess) -> DbResult<i64> {
    Ok(crate::session::read_conn(session).query_row("SELECT COUNT(*) FROM sqlite_schema WHERE type='table' AND name IN ('file_entries','artifacts','timeline_events')", [], |row| row.get(0))?)
}

/// Verify the exact generation pinned by a source capability without exposing storage handles.
pub fn verified_generation_manifest(
    session: &impl SourceReadAccess,
    source: &str,
) -> DbResult<crate::store::SourceGenerationManifest> {
    let store = crate::runtime::require_source_store_from_access_raw(session)?;
    crate::store::verify_source_generation_with_control(
        &store,
        source,
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
}
