use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{ActivitySubject, StructureRequest};

use super::{
    super::{frontier::CapabilityEntry, source_scope_id, ActivityDag},
    TargetControlError, TargetControlResult,
};

/// Consumer and published-producer relations over the runtime's existing DAG.
#[derive(Clone)]
pub struct TargetConsumers {
    pub(super) explicit: bool,
    pub(super) known: BTreeSet<String>,
    pub(super) requested: BTreeSet<String>,
    pub(super) roots: BTreeMap<String, BTreeSet<String>>,
    pub(super) discovery: BTreeMap<String, BTreeSet<String>>,
    pub(super) required: BTreeMap<String, BTreeSet<String>>,
    pub(super) aliases: BTreeMap<String, BTreeSet<String>>,
    pub(in crate::structure_runtime) producers: BTreeMap<String, String>,
    pub(super) scope_id: String,
    pub(super) request_id: String,
    pub(super) limit: usize,
}

impl TargetConsumers {
    pub(super) fn for_submission(
        submission: &domain::structure::StructureSubmission,
    ) -> TargetControlResult<Self> {
        submission
            .validate()
            .map_err(|_| TargetControlError::InvalidRequest)?;
        let mut known = BTreeSet::new();
        if submission.targets.is_empty() {
            for input in &submission.inputs {
                let id = match input {
                    domain::structure::StructureInputRef::Registered { capture } => {
                        domain::structure::canonical_identity("source-capture-v1", capture)
                            .map_err(|_| TargetControlError::InvalidRequest)?
                    }
                    input => input
                        .identity()
                        .map_err(|_| TargetControlError::InvalidRequest)?,
                };
                known.insert(id);
            }
        } else {
            for target in &submission.targets {
                known.insert(
                    target
                        .identity()
                        .map_err(|_| TargetControlError::InvalidRequest)?,
                );
            }
        }
        Ok(Self {
            explicit: !submission.targets.is_empty(),
            requested: known.clone(),
            known,
            roots: BTreeMap::new(),
            discovery: BTreeMap::new(),
            required: BTreeMap::new(),
            aliases: BTreeMap::new(),
            producers: BTreeMap::new(),
            scope_id: submission.case_id.clone(),
            request_id: submission
                .identity()
                .map_err(|_| TargetControlError::InvalidRequest)?,
            limit: submission.resource_policy.active_work_items as usize,
        })
    }

    pub fn new(request: &StructureRequest) -> TargetControlResult<Self> {
        request
            .validate()
            .map_err(|_| TargetControlError::InvalidRequest)?;
        let explicit = !request.targets.is_empty();
        let known: BTreeSet<String> = if explicit {
            request
                .targets
                .iter()
                .map(|target| {
                    target
                        .identity()
                        .map_err(|_| TargetControlError::InvalidRequest)
                })
                .collect::<TargetControlResult<_>>()?
        } else {
            request
                .source_scope
                .iter()
                .map(|capture| {
                    ActivitySubject::Source {
                        capture: capture.clone(),
                    }
                    .identity()
                    .map_err(|_| TargetControlError::InvalidRequest)
                })
                .collect::<TargetControlResult<_>>()?
        };
        Ok(Self {
            explicit,
            requested: known.clone(),
            known,
            roots: BTreeMap::new(),
            discovery: BTreeMap::new(),
            required: BTreeMap::new(),
            aliases: BTreeMap::new(),
            producers: BTreeMap::new(),
            scope_id: source_scope_id(request)?,
            request_id: request
                .identity()
                .map_err(|_| TargetControlError::InvalidRequest)?,
            limit: request.resource_policy.active_work_items as usize,
        })
    }

    pub(crate) fn observe(&mut self, dag: &ActivityDag) -> TargetControlResult<()> {
        for (key, definition) in dag.definitions() {
            if definition.scope_id != self.scope_id {
                return Err(TargetControlError::ScopeMismatch);
            }
            let consumer = definition
                .subject
                .identity()
                .map_err(|_| TargetControlError::InvalidRequest)?;
            if self.explicit && !self.known.contains(&consumer) {
                continue;
            }
            if self.known.len() >= 4096 && !self.known.contains(&consumer) {
                return Err(TargetControlError::Capacity);
            }
            self.known.insert(consumer.clone());
            self.roots.entry(consumer).or_default().insert(key.clone());
        }
        self.index_analysis_targets(dag)?;
        Ok(())
    }

    /// Attach only the discovery work actually required by the named request targets.
    pub(crate) fn require_discovery(
        &mut self,
        dag: &ActivityDag,
        target_id: &str,
        work_key: &str,
    ) -> TargetControlResult<()> {
        self.require_target(target_id)?;
        let activity = dag
            .get(work_key)
            .ok_or_else(|| TargetControlError::UnknownActivity(work_key.into()))?;
        if activity.subject.source().is_none() || activity.scope_id != self.scope_id {
            return Err(TargetControlError::ScopeMismatch);
        }
        let roots = self.discovery.entry(target_id.into()).or_default();
        if roots.len() >= self.limit && !roots.contains(work_key) {
            return Err(TargetControlError::Capacity);
        }
        roots.insert(work_key.into());
        Ok(())
    }

    /// Called with an actual successful bootstrap input-to-capture association.
    pub fn bind_input(
        &mut self,
        input_subject_id: &str,
        source_subject_id: &str,
    ) -> TargetControlResult<()> {
        if self.explicit || input_subject_id.trim().is_empty() {
            return Err(TargetControlError::InvalidRequest);
        }
        self.require_target(source_subject_id)?;
        if self.aliases.len() >= 4096 && !self.aliases.contains_key(input_subject_id) {
            return Err(TargetControlError::Capacity);
        }
        self.aliases
            .entry(input_subject_id.into())
            .or_default()
            .insert(source_subject_id.into());
        self.known.remove(input_subject_id);
        Ok(())
    }

    /// Index committed checkpoint relations even when its old proof is currently unavailable.
    /// This records dependency demand only and never renews read or publication authorization.
    pub(crate) fn record_capabilities(
        &mut self,
        dag: &ActivityDag,
        work_key: &str,
        capabilities: &[CapabilityEntry],
    ) -> TargetControlResult<()> {
        for entry in capabilities {
            entry.validate().map_err(super::super::RuntimeError::from)?;
        }
        self.record_validated_capabilities(dag, work_key, capabilities)
    }

    pub(in crate::structure_runtime) fn record_validated_capabilities(
        &mut self,
        dag: &ActivityDag,
        work_key: &str,
        capabilities: &[CapabilityEntry],
    ) -> TargetControlResult<()> {
        if dag.get(work_key).is_none() {
            return Err(TargetControlError::UnknownActivity(work_key.into()));
        }
        for entry in capabilities {
            if entry.scope_id != self.scope_id {
                return Err(TargetControlError::ScopeMismatch);
            }
            if self.producers.len() >= self.limit.saturating_mul(8)
                && !self.producers.contains_key(&entry.capability.id)
            {
                return Err(TargetControlError::Capacity);
            }
            self.producers
                .entry(entry.capability.id.clone())
                .or_insert_with(|| work_key.into());
        }
        Ok(())
    }

    pub fn targets(&self) -> &BTreeSet<String> {
        &self.known
    }

    pub(in crate::structure_runtime) fn retire(&mut self, keys: &BTreeSet<String>) {
        for relations in [&mut self.roots, &mut self.discovery, &mut self.required] {
            for values in relations.values_mut() {
                values.retain(|key| !keys.contains(key));
            }
            relations.retain(|_, values| !values.is_empty());
        }
        self.producers.retain(|_, key| !keys.contains(key));
    }

    pub(super) fn require_target(&self, target: &str) -> TargetControlResult<()> {
        if !self.known.contains(target) {
            return Err(TargetControlError::UnknownTarget(target.into()));
        }
        Ok(())
    }
}
