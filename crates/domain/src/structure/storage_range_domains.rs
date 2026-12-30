use std::collections::{BTreeMap, BTreeSet};

use super::{
    operation_validation, OperationModelError, ReadOperation, ReadOperationNode, ReadOperationPlan,
    StorageRoot,
};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RangeDomains {
    pub roots: BTreeSet<String>,
    pub shared_roots: BTreeSet<String>,
    pub lost_on_failure: BTreeSet<String>,
}

#[derive(Default)]
struct Dependencies {
    roots: BTreeSet<usize>,
    lost: BTreeSet<usize>,
}

impl ReadOperationPlan {
    /// Evaluate one physical failure at a time over the selected byte mappings.
    /// Deferred native operations have no backing proof until they are expanded.
    pub fn range_domains(
        &self,
        roots: &[StorageRoot],
        recovery_width: impl Fn(&ReadOperationNode) -> Option<usize>,
    ) -> Result<Option<RangeDomains>, OperationModelError> {
        let order = operation_validation::validate_plan(self)?;
        let mut identities = BTreeMap::new();
        let mut leaves = BTreeMap::new();
        for root in roots {
            let next = identities.len();
            let index = *identities.entry(root.identity()).or_insert(next);
            leaves.insert(
                root.capture.source.source_id.as_str(),
                (index, &root.capture),
            );
        }
        let mut dependencies = BTreeMap::new();
        let mut shared = BTreeSet::new();
        let mut used = BTreeMap::new();
        for node in order {
            let input = |i: &super::OperationInput| &dependencies[i.operation_id.as_str()];
            let result = match &node.operation {
                ReadOperation::ReadBackingRange { backing, .. } => {
                    let id = backing.capture.source.source_id.as_str();
                    let Some(&(index, capture)) = leaves.get(id) else {
                        return Ok(None);
                    };
                    if capture != &backing.capture {
                        return Ok(None);
                    }
                    used.insert(id, index);
                    Dependencies {
                        roots: [index].into(),
                        lost: [index].into(),
                    }
                }
                ReadOperation::NativeRange { .. } => return Ok(None),
                ReadOperation::NativeReplicaComparison { copies, .. } => {
                    protected(copies.iter().map(input), 1, &mut shared)
                }
                ReadOperation::NativeRecovery {
                    direct, helpers, ..
                } => {
                    let Some(required) = recovery_width(node) else {
                        return Ok(None);
                    };
                    // The native helper set includes the target slot when present.
                    let mut result = protected(helpers.iter().map(input), required, &mut shared);
                    if let Some(direct) = direct {
                        let target = input(direct);
                        result.roots.extend(&target.roots);
                        result.lost.retain(|id| target.lost.contains(id));
                    }
                    result
                }
                operation => {
                    let mut result = Dependencies::default();
                    for parent in operation.inputs().into_iter().map(input) {
                        result.roots.extend(&parent.roots);
                        result.lost.extend(&parent.lost);
                    }
                    result
                }
            };
            dependencies.insert(node.id.as_str(), result);
        }
        let output = &dependencies[self.root_operation_id.as_str()];
        let mut result = RangeDomains::default();
        for (id, index) in used {
            result.roots.insert(id.to_owned());
            if shared.contains(&index) {
                result.shared_roots.insert(id.to_owned());
            }
            if output.lost.contains(&index) {
                result.lost_on_failure.insert(id.to_owned());
            }
        }
        Ok(Some(result))
    }
}

fn protected<'a>(
    inputs: impl ExactSizeIterator<Item = &'a Dependencies>,
    required: usize,
    shared: &mut BTreeSet<usize>,
) -> Dependencies {
    let present = inputs.len();
    let mut result = Dependencies::default();
    let mut losses = BTreeMap::<usize, usize>::new();
    for branch in inputs {
        for &id in &branch.roots {
            if !result.roots.insert(id) {
                shared.insert(id);
            }
        }
        for &id in &branch.lost {
            *losses.entry(id).or_default() += 1;
        }
    }
    for (id, count) in losses {
        if present - count < required {
            result.lost.insert(id);
        }
    }
    result
}
