use domain::structure::{
    CancellationScope, RunOwner, StructureRequest, TargetFailure, TargetResult,
};
use rusqlite::Connection;

use super::{
    super::{ActivityDag, RuntimeError},
    PersistedTargetControl, RuntimeTargetControl,
};

impl RuntimeTargetControl {
    /// Call inside the existing Immediate transaction before persisting checkpoint metadata.
    pub(in crate::structure_runtime) fn guard_publication(
        &self,
        connection: &Connection,
        owner: &RunOwner,
        request: &StructureRequest,
        dag: &ActivityDag,
        key: &str,
        results: &mut Vec<TargetResult>,
    ) -> Result<(), RuntimeError> {
        if connection.is_autocommit() {
            return Err(RuntimeError::InvalidDefinition);
        }
        let control = PersistedTargetControl::load(connection, owner)?;
        let plan = self.demand(&control, request, dag)?;
        if !plan.needs(key) {
            return Err(RuntimeError::Target(TargetFailure::Cancelled {
                scope: if control.is_run_cancelled() {
                    CancellationScope::Run
                } else {
                    CancellationScope::Target
                },
            }));
        }
        plan.retain_target_results(results);
        Ok(())
    }
}
