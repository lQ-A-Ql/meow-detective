use domain::structure::RunOwner;
use domain::structure::RunState;
use persistence_sqlite::repositories::{JobRepo, StructureRunControlRepo, StructureRunRepo};
use persistence_sqlite::CaseWriteSession;

use crate::structure_runtime::{RunTaskCompletion, RuntimeCapabilityPort};

use super::Result;

/// Finish only empty, unstarted cancellation control records; never publish evidence.
pub(super) fn settle(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    request_cancel: bool,
) -> Result<bool> {
    connection.with_immediate_tx(|transaction| {
        Ok(StructureRunControlRepo::new(transaction)
            .settle_unstarted_cancel_in_transaction(owner, request_cancel)?)
    })
}

/// Only the live caller that newly settled the attempt emits its terminal event.
pub(super) fn settle_live(
    connection: &mut CaseWriteSession,
    request_cancel: bool,
    capabilities: &dyn RuntimeCapabilityPort,
    completion: RunTaskCompletion<'_>,
) -> Result<bool> {
    let (settled, already_cancelled) = connection.with_immediate_tx(|transaction| {
        let already_cancelled = StructureRunRepo::new(transaction)
            .get(&completion.owner.key)?
            .is_some_and(|run| run.state == RunState::Cancelled)
            && JobRepo::new(transaction)
                .find_by_id(completion.job)?
                .is_some_and(|job| job.status == "cancelled");
        let settled = StructureRunControlRepo::new(transaction)
            .settle_unstarted_cancel_in_transaction(completion.owner, request_cancel)?;
        Ok::<_, super::StructureRunControlError>((settled, already_cancelled))
    })?;
    if settled && !already_cancelled {
        capabilities.finish_run_task(connection, completion)?;
    }
    Ok(settled)
}
