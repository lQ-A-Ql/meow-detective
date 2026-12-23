//! Semantic fixtures for provenance assertion version checks and digest rollback tests.

use crate::{
    session::{read_conn, write_conn},
    CaseReadAccess, CaseWriteAccess, DbResult,
};

/// Count immutable semantic versions after a digest publication attempt.
pub fn assertion_version_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM provenance_assertion_versions",
        [],
        |row| row.get(0),
    )?)
}

/// Reject the digest projection write to verify publication and projection atomicity.
pub fn reject_digest_projection_writes(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session).execute_batch(
        "CREATE TEMP TRIGGER fail_digest_projection
         BEFORE INSERT ON evidence_digests
         BEGIN SELECT RAISE(ABORT, 'injected digest projection failure'); END;",
    )?;
    Ok(())
}
