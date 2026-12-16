//! Semantic fault and corruption fixtures for source reconstruction contracts.

use crate::{
    repositories::catalog_publication_repo::CatalogPublication, CaseReadAccess, CaseWriteAccess,
    DbResult,
};

/// Source-state transition rejected by an injected persistence failure.
#[derive(Clone, Copy)]
pub enum ImportStateFailure {
    Ready,
    FirstReady,
    Failed,
}

/// Install or clear the source-state failure used by publication rollback tests.
pub fn set_import_state_failure(
    session: &(impl CaseWriteAccess + ?Sized),
    failure: Option<ImportStateFailure>,
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS temp.reconstruction_import_state_failure;")?;
    let Some(failure) = failure else {
        return Ok(());
    };
    let statement = match failure {
        ImportStateFailure::Ready => {
            "CREATE TEMP TRIGGER reconstruction_import_state_failure
             BEFORE UPDATE OF import_state ON data_sources
             WHEN NEW.import_state = 'ready'
             BEGIN SELECT RAISE(ABORT, 'injected ready publication failure'); END;"
        }
        ImportStateFailure::FirstReady => {
            "CREATE TEMP TRIGGER reconstruction_import_state_failure
             BEFORE UPDATE OF import_state ON data_sources
             WHEN NEW.id = 'rbd-first-publication' AND NEW.import_state = 'ready'
             BEGIN SELECT RAISE(ABORT, 'injected first publication failure'); END;"
        }
        ImportStateFailure::Failed => {
            "CREATE TEMP TRIGGER reconstruction_import_state_failure
             BEFORE UPDATE OF import_state ON data_sources
             WHEN NEW.import_state = 'failed'
             BEGIN SELECT RAISE(ABORT, 'injected failed-state publication failure'); END;"
        }
    };
    conn.execute_batch(statement)?;
    Ok(())
}

/// Seed the completed publication boundary used by crash recovery fixtures.
pub fn seed_published_catalog(
    session: &(impl CaseWriteAccess + ?Sized),
    publication: &CatalogPublication,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "INSERT INTO data_source_catalog_publications (
            data_source_id, attempt_id, input_fingerprint, source_db_rel_path,
            catalog_digest, seal, state, published_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'published', datetime('now'))",
        rusqlite::params![
            publication.data_source_id.0,
            publication.attempt_id,
            publication.input_fingerprint,
            publication.source_db_rel_path,
            publication.catalog_digest,
            publication.seal,
        ],
    )?;
    Ok(())
}

/// Reproduce a crash after the database rename but before marking publication complete.
pub fn restore_prepared_catalog_publication(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE data_source_catalog_publications
         SET state = 'prepared', published_at = NULL WHERE data_source_id = ?1",
        [source_id],
    )?;
    Ok(())
}

/// Persisted field damaged by the catalog corruption fixture.
pub enum CatalogCorruption<'a> {
    Seal(&'a str),
    SourcePath(&'a str),
    Digest(&'a str),
}

/// Damage one stored publication field without repairing its cryptographic seal.
pub fn corrupt_catalog_publication(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &str,
    corruption: CatalogCorruption<'_>,
) -> DbResult<()> {
    let (statement, value) = match corruption {
        CatalogCorruption::Seal(value) => (
            "UPDATE data_source_catalog_publications SET seal = ?1 WHERE data_source_id = ?2",
            value,
        ),
        CatalogCorruption::SourcePath(value) => (
            "UPDATE data_source_catalog_publications SET source_db_rel_path = ?1
             WHERE data_source_id = ?2",
            value,
        ),
        CatalogCorruption::Digest(value) => (
            "UPDATE data_source_catalog_publications SET catalog_digest = ?1
             WHERE data_source_id = ?2",
            value,
        ),
    };
    crate::session::write_conn(session).execute(statement, [value, source_id])?;
    Ok(())
}

/// Remove the immutable view attempt so a deliberately inconsistent replacement can be seeded.
pub fn remove_view_attempt(
    session: &(impl CaseWriteAccess + ?Sized),
    derived_source_id: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "DELETE FROM structure_view_attempts WHERE derived_source_id = ?1",
        [derived_source_id],
    )?;
    Ok(())
}

/// Remove one dependency from an otherwise complete RBD view lineage.
pub fn remove_first_view_input(
    session: &(impl CaseWriteAccess + ?Sized),
    derived_source_id: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "DELETE FROM structure_view_inputs
         WHERE derived_source_id = ?1 AND parent_source_id = (
             SELECT parent_source_id FROM structure_view_inputs
             WHERE derived_source_id = ?1 ORDER BY parent_source_id LIMIT 1
         )",
        [derived_source_id],
    )?;
    Ok(())
}

/// Count registered sources to prove rejected requests did not create registrations.
pub fn registered_source_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM data_sources",
        [],
        |row| row.get(0),
    )?)
}

/// Produce an absent-row persistence error without exposing a row or SQL boundary.
pub fn missing_required_row_error(session: &(impl CaseReadAccess + ?Sized)) -> crate::DbError {
    crate::session::read_conn(session)
        .query_row("SELECT 1 WHERE 0", [], |row| row.get::<_, i64>(0))
        .expect_err("fixture query cannot return a row")
        .into()
}

/// Identify the precise absent-row failure retained by a downstream error boundary.
pub fn is_missing_required_row_error(error: &crate::DbError) -> bool {
    matches!(
        error,
        crate::DbError::Sqlite(rusqlite::Error::QueryReturnedNoRows)
    )
}
