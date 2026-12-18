//! Named scheduling points for deterministic case-session race tests.

use crate::{CaseReadSession, CaseWriteSession, DbResult};

/// Invoke a callback once, immediately before the first source-revision table read.
pub fn on_next_source_revision_read(
    session: &mut CaseReadSession,
    mut callback: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    let mut started = false;
    session.test_connection_mut().authorizer(Some(
        move |context: rusqlite::hooks::AuthContext<'_>| {
            if !started
                && matches!(
                    context.action,
                    rusqlite::hooks::AuthAction::Read {
                        table_name: "source_revisions",
                        ..
                    }
                )
            {
                started = true;
                callback();
            }
            rusqlite::hooks::Authorization::Allow
        },
    ))?;
    Ok(())
}

/// Notify a fixture when the next explicit transaction requests writer admission.
pub fn on_next_transaction_start(
    session: &mut CaseWriteSession,
    mut callback: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    let mut started = false;
    session.test_connection_mut().authorizer(Some(
        move |context: rusqlite::hooks::AuthContext<'_>| {
            if !started
                && matches!(
                    context.action,
                    rusqlite::hooks::AuthAction::Transaction { .. }
                )
            {
                started = true;
                callback();
            }
            rusqlite::hooks::Authorization::Allow
        },
    ))?;
    Ok(())
}

/// Invoke once just before the claim writes its phase row, after its validation reads.
pub fn before_processing_phase_insert(
    session: &mut CaseWriteSession,
    mut callback: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    let mut started = false;
    session.test_connection_mut().authorizer(Some(
        move |context: rusqlite::hooks::AuthContext<'_>| {
            if !started
                && matches!(
                    context.action,
                    rusqlite::hooks::AuthAction::Insert {
                        table_name: "data_source_processing_phases",
                    }
                )
            {
                started = true;
                callback();
            }
            rusqlite::hooks::Authorization::Allow
        },
    ))?;
    Ok(())
}

/// Invoke once when the digest result query is prepared, after file-ref validation.
/// The callback must use a separate writer and never reenter this session.
pub fn on_next_evidence_digest_read(
    session: &mut CaseReadSession,
    mut callback: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    let mut started = false;
    session.test_connection_mut().authorizer(Some(
        move |context: rusqlite::hooks::AuthContext<'_>| {
            if !started
                && matches!(
                    context.action,
                    rusqlite::hooks::AuthAction::Read {
                        table_name: "evidence_digests",
                        ..
                    }
                )
            {
                started = true;
                callback();
            }
            rusqlite::hooks::Authorization::Allow
        },
    ))?;
    Ok(())
}
