use std::collections::{BTreeMap, BTreeSet};

use domain::structure::StructureRequest;

use super::{super::ActivityDag, TargetConsumers, TargetControlError, TargetControlResult};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DemandPlan {
    pub active_targets: BTreeSet<String>,
    pub cancelled_targets: BTreeSet<String>,
    pub unresolved_targets: BTreeSet<String>,
    pub work_consumers: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicationDemand {
    pub needed: bool,
    pub consumers: BTreeSet<String>,
}

impl DemandPlan {
    pub fn build(
        request: &StructureRequest,
        dag: &ActivityDag,
        consumers: &TargetConsumers,
        active_targets: BTreeSet<String>,
        cancelled_targets: BTreeSet<String>,
    ) -> TargetControlResult<Self> {
        if request
            .identity()
            .map_err(|_| TargetControlError::InvalidRequest)?
            != consumers.request_id
            || !active_targets.is_disjoint(&cancelled_targets)
        {
            return Err(TargetControlError::ScopeMismatch);
        }
        Self::build_validated(request, dag, consumers, active_targets, cancelled_targets)
    }

    pub fn build_validated(
        request: &StructureRequest,
        dag: &ActivityDag,
        consumers: &TargetConsumers,
        active_targets: BTreeSet<String>,
        cancelled_targets: BTreeSet<String>,
    ) -> TargetControlResult<Self> {
        let mut plan = Self {
            active_targets,
            cancelled_targets,
            ..Default::default()
        };
        for target in &plan.cancelled_targets {
            consumers.require_target(target)?;
        }
        let mut root_consumers = BTreeMap::<String, BTreeSet<String>>::new();
        for target in &plan.active_targets {
            consumers.require_target(target)?;
            let roots = consumers.target_roots(target)?;
            if roots.is_empty() {
                plan.unresolved_targets.insert(target.clone());
            }
            for root in roots {
                root_consumers
                    .entry(root)
                    .or_default()
                    .insert(target.clone());
            }
        }
        let mut allocation_bytes = 0u64;
        for (root, targets) in root_consumers {
            for key in closure(dag, consumers, BTreeSet::from([root]))? {
                for target in &targets {
                    allocation_bytes = allocation_bytes
                        .checked_add((key.len() + target.len() + 128) as u64)
                        .ok_or(TargetControlError::Capacity)?;
                    plan.work_consumers
                        .entry(key.clone())
                        .or_default()
                        .insert(target.clone());
                }
            }
            if allocation_bytes > request.resource_policy.bytes {
                return Err(TargetControlError::Capacity);
            }
        }
        Ok(plan)
    }

    pub fn publication(&self, work_key: &str) -> PublicationDemand {
        let consumers = self
            .work_consumers
            .get(work_key)
            .cloned()
            .unwrap_or_default();
        PublicationDemand {
            needed: !consumers.is_empty(),
            consumers,
        }
    }

    pub fn needs(&self, work_key: &str) -> bool {
        self.work_consumers
            .get(work_key)
            .is_some_and(|consumers| !consumers.is_empty())
    }
}

pub(super) fn dependencies(
    dag: &ActivityDag,
    consumers: &TargetConsumers,
    key: &str,
) -> TargetControlResult<BTreeSet<String>> {
    let definition = dag
        .get(key)
        .ok_or_else(|| TargetControlError::UnknownActivity(key.into()))?;
    let mut inputs = definition.dependencies.clone();
    for id in &definition.work.input_capability_versions {
        if let Some(producer) = consumers.producers.get(id) {
            if producer == key {
                return Err(TargetControlError::ProducerConflict);
            }
            inputs.insert(producer.clone());
        }
    }
    Ok(inputs)
}

pub(super) fn closure(
    dag: &ActivityDag,
    consumers: &TargetConsumers,
    roots: BTreeSet<String>,
) -> TargetControlResult<BTreeSet<String>> {
    let mut visited = BTreeSet::new();
    let mut pending = roots.into_iter().collect::<Vec<_>>();
    while let Some(key) = pending.pop() {
        if dag.get(&key).is_none() && dag.has_dependency(&key) {
            continue;
        }
        if visited.insert(key.clone()) {
            if visited.len() > consumers.limit {
                return Err(TargetControlError::Capacity);
            }
            pending.extend(dependencies(dag, consumers, &key)?);
        }
    }
    Ok(visited)
}

pub(super) fn terminal_roots(
    dag: &ActivityDag,
    consumers: &TargetConsumers,
    roots: BTreeSet<String>,
) -> TargetControlResult<BTreeSet<String>> {
    let mut ancestors = BTreeSet::new();
    for root in &roots {
        ancestors.extend(closure(
            dag,
            consumers,
            dependencies(dag, consumers, root)?,
        )?);
    }
    Ok(roots.difference(&ancestors).cloned().collect())
}
