use std::collections::{BTreeMap, BTreeSet};

use domain::structure::StructureRequest;

use super::{super::ActivityDag, TargetConsumers, TargetControlError, TargetControlResult};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DemandPlan {
    pub active_targets: BTreeSet<String>,
    pub cancelled_targets: BTreeSet<String>,
    pub work_consumers: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicationDemand {
    pub needed: bool,
    pub consumers: BTreeSet<String>,
}

impl DemandPlan {
    pub(crate) fn build_validated(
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
        for target in &plan.active_targets {
            consumers.require_target(target)?;
        }
        plan.refresh_relations(request, dag, consumers)?;
        Ok(plan)
    }

    pub(super) fn refresh_relations(
        &mut self,
        request: &StructureRequest,
        dag: &ActivityDag,
        consumers: &TargetConsumers,
    ) -> TargetControlResult<()> {
        self.work_consumers.clear();
        let targets = consumers
            .roots
            .keys()
            .chain(consumers.discovery.keys())
            .chain(consumers.required.keys())
            .chain(consumers.aliases.keys())
            .collect::<BTreeSet<_>>();
        let mut root_consumers = BTreeMap::<String, BTreeSet<String>>::new();
        for target in targets
            .into_iter()
            .filter(|target| self.active_targets.contains(*target))
        {
            let roots = consumers.target_roots(target)?;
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
                    self.work_consumers
                        .entry(key.clone())
                        .or_default()
                        .insert(target.clone());
                }
            }
            if allocation_bytes > request.resource_policy.bytes {
                return Err(TargetControlError::Capacity);
            }
        }
        Ok(())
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

#[cfg(test)]
#[path = "../../../tests/unit/structure_target_demand_helpers.rs"]
mod tests;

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
