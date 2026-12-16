use domain::structure::RunOwner;
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::CaseReadAccess;

use super::TargetControlResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedTargetControl {
    pub selection: Option<RunControlScope>,
    pub cancellation: Option<RunControlScope>,
    pub retry_from: Option<RunOwner>,
}

impl PersistedTargetControl {
    /// Publication callers read this inside their existing Immediate transaction.
    pub fn load(
        connection: &(impl CaseReadAccess + ?Sized),
        owner: &RunOwner,
    ) -> TargetControlResult<Self> {
        let snapshot = StructureRunControlRepo::new(connection).snapshot(owner)?;
        Ok(Self {
            selection: snapshot.selection,
            cancellation: snapshot.cancellation,
            retry_from: snapshot.retry_from,
        })
    }

    pub fn is_run_cancelled(&self) -> bool {
        matches!(self.cancellation, Some(RunControlScope::Run))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/structure_target_control_helpers.rs"]
mod tests;
