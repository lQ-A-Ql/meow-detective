use crate::{CaseReadAccess, CaseWriteAccess, DbResult};
use domain::structure::{RunKey, RunOwner};
use rusqlite::params;

#[derive(Clone, Copy, Debug)]
pub enum ControlHistory {
    Cancellations,
    RetryIntents,
    AttemptSelections,
    SelectionMembers,
    Runs,
    Attempts,
}

impl ControlHistory {
    fn table(self) -> &'static str {
        match self {
            Self::Cancellations => "structure_run_cancellations",
            Self::RetryIntents => "structure_run_retry_intents",
            Self::AttemptSelections => "structure_run_attempt_selections",
            Self::SelectionMembers => "structure_run_selection_members",
            Self::Runs => "structure_runs",
            Self::Attempts => "structure_run_attempts",
        }
    }
}

pub fn delete_owned_cancellations(
    session: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "DELETE FROM structure_run_cancellations WHERE case_id=?1",
        [&owner.key.case_id],
    )?;
    Ok(())
}

pub fn rewrite_retry_scope_as_run(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE structure_run_retry_intents SET scope_json=?1",
        [r#"{"kind":"run"}"#],
    )?;
    Ok(())
}

pub fn retry_admission_counts(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(u64, u64, u64)> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT (SELECT COUNT(*) FROM structure_run_attempts),
            (SELECT COUNT(*) FROM structure_run_retry_intents),(SELECT COUNT(*) FROM jobs)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?)
}

pub fn control_history_count(
    session: &(impl CaseReadAccess + ?Sized),
    history: ControlHistory,
) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        &format!("SELECT COUNT(*) FROM {}", history.table()),
        [],
        |row| row.get(0),
    )?)
}

pub fn delete_control_history(
    session: &(impl CaseWriteAccess + ?Sized),
    history: ControlHistory,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(&format!("DELETE FROM {}", history.table()), [])?;
    Ok(())
}

pub fn run_cancellation_count(
    session: &(impl CaseReadAccess + ?Sized),
    key: &RunKey,
) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM structure_run_cancellations WHERE case_id=?1 AND run_id=?2",
        params![key.case_id, key.run_id],
        |row| row.get(0),
    )?)
}
