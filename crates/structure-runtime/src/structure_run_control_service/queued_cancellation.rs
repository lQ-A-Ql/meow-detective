use domain::structure::RunOwner;
use domain::{structure::RunState, CaseId};
use persistence_sqlite::repositories::{JobRepo, StructureRunControlRepo, StructureRunRepo};
use persistence_sqlite::{CaseWriteSession, CaseWriteTx};

use crate::structure_run_event_service::structure_run_snapshot_signal;
use crate::structure_runtime::{RunTaskCompletion, RuntimeCapabilityPort};

use super::Result;

/// Finish only empty, unstarted cancellation control records; never publish evidence.
pub(super) fn settle(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    request_cancel: bool,
) -> Result<bool> {
    Ok(settle_status(connection, owner, request_cancel)?.is_some())
}

/// None means this path did not handle the run. Some(false) means the
/// cancellation was already settled, so recovery must not count it again.
pub(super) fn settle_status(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    request_cancel: bool,
) -> Result<Option<bool>> {
    connection
        .with_immediate_tx(|transaction| settle_in_transaction(transaction, owner, request_cancel))
}

fn settle_in_transaction(
    transaction: &CaseWriteTx<'_>,
    owner: &RunOwner,
    request_cancel: bool,
) -> Result<Option<bool>> {
    let existing = StructureRunRepo::new(transaction).get(&owner.key)?;
    let already_cancelled = existing
        .filter(|run| run.state == RunState::Cancelled && run.registration.owner == *owner)
        .and_then(|run| run.registration.job_id)
        .map(domain::JobId)
        .map(|job| JobRepo::new(transaction).find_by_id(&job))
        .transpose()?
        .flatten()
        .is_some_and(|job| job.status == "cancelled");
    let settled = StructureRunControlRepo::new(transaction)
        .settle_unstarted_cancel_in_transaction(owner, request_cancel)?;
    Ok(settled.then_some(!already_cancelled))
}

/// Only the caller that newly settles the attempt notifies live subscribers.
/// Unlike an executed run, this path never starts the journal observer.
pub(super) fn settle_live(
    connection: &mut CaseWriteSession,
    request_cancel: bool,
    capabilities: &dyn RuntimeCapabilityPort,
    completion: RunTaskCompletion<'_>,
) -> Result<bool> {
    let progress = capabilities.processing_progress();
    let (settled, newly_settled, signal) = connection.with_immediate_tx(|transaction| {
        let settlement = settle_in_transaction(transaction, completion.owner, request_cancel)?;
        let settled = settlement.is_some();
        let newly_settled = settlement == Some(true);
        // Capture the winning attempt's terminal sequence inside the writer
        // transaction, but never notify a subscriber before it commits.
        let signal = if newly_settled && progress.is_some() {
            Some(structure_run_snapshot_signal(
                transaction,
                &CaseId(completion.owner.key.case_id.clone()),
                completion.owner,
            )?)
        } else {
            None
        };
        Ok::<_, super::StructureRunControlError>((settled, newly_settled, signal))
    })?;
    if newly_settled {
        let finished = capabilities.finish_run_task(connection, completion);
        // A later capability/job delivery error must not hide the committed Run.
        if let (Some(progress), Some(signal)) = (progress, signal) {
            progress.run_changed(&signal);
        }
        finished?;
    }
    Ok(settled)
}
