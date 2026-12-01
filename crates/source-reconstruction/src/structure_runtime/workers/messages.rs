use std::{collections::BTreeMap, fmt, sync::Arc};

use super::super::{
    ActivityDefinition, ActivityOutput, ActivityProof, ExecutableRegistry, RuntimeError,
};
use super::WorkerPoolLimits;

pub struct ActivityWorkItem<P = ()> {
    pub(super) key: String,
    pub(super) definition: ActivityDefinition,
    pub(super) input_proofs: BTreeMap<String, Arc<ActivityProof>>,
    pub(super) permit: P,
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
            permit,
        })
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn input_proof_count(&self) -> usize {
        self.input_proofs.len()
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
