use domain::structure::{ReadOperation, ReadOperationPlan, TargetSelector};

use super::{ActivityDefinition, ActivityProof, RuntimeError};

pub(super) fn validate(
    plan: &ReadOperationPlan,
    activity: &ActivityDefinition,
    proof: &ActivityProof,
) -> Result<(), RuntimeError> {
    plan.validate().map_err(|_| RuntimeError::InvalidOutput)?;
    let TargetSelector::Block { range, view_id } = &activity.target else {
        return Err(RuntimeError::InvalidOutput);
    };
    if plan.view_id != *view_id
        || plan.target_id
            != activity
                .target
                .identity()
                .map_err(|_| RuntimeError::InvalidOutput)?
    {
        return Err(RuntimeError::InvalidOutput);
    }
    let root = plan
        .operations
        .iter()
        .find(|node| node.id == plan.root_operation_id)
        .ok_or(RuntimeError::InvalidOutput)?;
    if root.output_range != *range {
        return Err(RuntimeError::InvalidOutput);
    }
    let receipt = proof.read_receipt().ok_or(RuntimeError::InvalidOutput)?;
    for operation in &plan.operations {
        if let ReadOperation::ReadBackingRange { backing, .. } = &operation.operation {
            if !receipt
                .dependency_revisions
                .contains(&backing.capture.source)
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
    }
    Ok(())
}
