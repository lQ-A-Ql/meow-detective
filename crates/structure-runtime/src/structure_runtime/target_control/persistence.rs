use domain::structure::{RunOwner, StructureRequest};
use persistence_sqlite::repositories::structure_run_control_repo::{
    RunControlScope, StructureRunControlRepo,
};
use rusqlite::Connection;

use super::{DemandPlan, TargetConsumers, TargetControlResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedTargetControl {
    pub selection: Option<RunControlScope>,
    pub cancellation: Option<RunControlScope>,
    pub retry_from: Option<RunOwner>,
}

impl PersistedTargetControl {
    /// Publication callers read this inside their existing Immediate transaction.
    pub fn load(connection: &Connection, owner: &RunOwner) -> TargetControlResult<Self> {
        let snapshot = StructureRunControlRepo::new(connection).snapshot(owner)?;
        Ok(Self {
            selection: snapshot.selection,
            cancellation: snapshot.cancellation,
            retry_from: snapshot.retry_from,
        })
    }

    pub fn demand(
        &self,
        request: &StructureRequest,
        dag: &super::super::ActivityDag,
        consumers: &TargetConsumers,
    ) -> TargetControlResult<DemandPlan> {
        let selected = consumers.resolve(self.selection.as_ref())?;
        let cancelled = match &self.cancellation {
            Some(scope) => consumers.resolve(Some(scope))?,
            None => Default::default(),
        };
        let cancelled = selected.intersection(&cancelled).cloned().collect();
        let active = selected.difference(&cancelled).cloned().collect();
        DemandPlan::build(request, dag, consumers, active, cancelled)
    }

    pub fn is_run_cancelled(&self) -> bool {
        matches!(self.cancellation, Some(RunControlScope::Run))
    }
}
