use domain::structure::RunOwner;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::CaseWriteSession;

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
