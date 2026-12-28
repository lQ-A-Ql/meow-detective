use std::{
    collections::BTreeMap,
    fmt,
    sync::{atomic::AtomicBool, Arc},
};

use source_kernel::resources::{ResourcePool, Workspace};

use super::super::{
    target_control::ActivityConsumers, ActivityDefinition, ActivityOutput, ActivityProof,
    ExecutableRegistry, RuntimeError,
};
use super::WorkerPoolLimits;

pub struct ActivityWorkItem<P = ()> {
    pub(super) key: String,
    pub(super) definition: ActivityDefinition,
    pub(super) input_proofs: BTreeMap<String, Arc<ActivityProof>>,
    pub(super) cancel: Option<Arc<AtomicBool>>,
    pub(super) consumers: ActivityConsumers,
    pub(super) resource_pool: Option<ResourcePool>,
    pub(super) permit: P,
    pub(super) output: Option<ActivityOutput>,
    pub(super) dispatch_reservation: Option<Box<dyn Send>>,
    pub(super) preparation_workspace: Option<Workspace>,
}

impl<P> ActivityWorkItem<P> {
    /// Seed capabilities need no proof. Only available proofs named by this
    /// activity's input capability versions enter the worker message.
    pub fn new(
        definition: ActivityDefinition,
        proofs: &BTreeMap<String, Arc<ActivityProof>>,
        permit: P,
        limits: WorkerPoolLimits,
    ) -> Result<Self, RuntimeError> {
        let key = definition.key()?;
        let consumers = ActivityConsumers::direct(&definition)?;
        if definition.work.input_capability_versions.len() > limits.input_proofs() {
            return Err(RuntimeError::Capacity);
        }
        let input_proofs = definition
            .work
            .input_capability_versions
            .iter()
            .filter_map(|key| proofs.get(key).map(|proof| (key.clone(), proof.clone())))
            .collect();
        Ok(Self {
            key,
            definition,
            input_proofs,
            cancel: None,
            consumers,
            resource_pool: None,
            permit,
            output: None,
            dispatch_reservation: None,
            preparation_workspace: None,
        })
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// The coordinator selects a token shared by every still-needed physical consumer.
    /// Without an override the work item inherits the worker context's run token.
    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.cancel = Some(cancel);
        self
    }

    pub fn with_resource_pool(mut self, pool: ResourcePool) -> Self {
        self.resource_pool = Some(pool);
        self
    }

    pub(in crate::structure_runtime) fn with_dispatch_reservation(
        mut self,
        reservation: Box<dyn Send>,
    ) -> Self {
        self.dispatch_reservation = Some(reservation);
        self
    }

    pub fn with_consumers(mut self, consumers: ActivityConsumers) -> Result<Self, RuntimeError> {
        consumers.validate_work(&self.definition)?;
        self.consumers = consumers;
        Ok(self)
    }

    pub(in crate::structure_runtime) fn with_preparation_workspace(
        mut self,
        workspace: Option<Workspace>,
    ) -> Self {
        self.preparation_workspace = workspace;
        self
    }

    pub(in crate::structure_runtime) fn with_output(mut self, output: ActivityOutput) -> Self {
        self.output = Some(output);
        self
    }

    pub(super) fn validate(
        &self,
        limits: WorkerPoolLimits,
        registry: &ExecutableRegistry,
    ) -> Result<(), RuntimeError> {
        if self.definition.work.input_capability_versions.len() > limits.input_proofs() {
            return Err(RuntimeError::Capacity);
        }
        let work = &self.definition.work;
        let descriptor = registry
            .get(&work.adapter_id, &work.operation_id)
            .ok_or(RuntimeError::MissingOperation)?
            .descriptor();
        if descriptor.adapter_version != work.adapter_version
            || descriptor.stage != self.definition.stage
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        Ok(())
    }
}

/// The permit remains owned by this message until the coordinator consumes
/// and releases it, including when execution returns an operational failure.
pub struct ActivityCompletion<P = ()> {
    pub key: String,
    pub result: Result<ActivityOutput, RuntimeError>,
    pub permit: P,
    pub(in crate::structure_runtime) ready_to_send_at: Option<std::time::Instant>,
    pub(in crate::structure_runtime) preparation: Option<Result<PreparedCompletion, RuntimeError>>,
}

pub(in crate::structure_runtime) struct PreparedCompletion {
    pub checkpoint: persistence_sqlite::repositories::RunCheckpoint,
    pub lineage: Option<crate::evidence_lineage::PreparedLineage>,
}

pub enum SubmitError<P = ()> {
    Full(Box<ActivityWorkItem<P>>),
    Stopped(Box<ActivityWorkItem<P>>),
    Rejected {
        item: Box<ActivityWorkItem<P>>,
        error: RuntimeError,
    },
}

impl<P> fmt::Debug for SubmitError<P> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full(item) => formatter.debug_tuple("Full").field(&item.key).finish(),
            Self::Stopped(item) => formatter.debug_tuple("Stopped").field(&item.key).finish(),
            Self::Rejected { item, error } => formatter
                .debug_struct("Rejected")
                .field("key", &item.key)
                .field("error", error)
                .finish(),
        }
    }
}
