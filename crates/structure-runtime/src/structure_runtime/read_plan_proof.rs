use domain::structure::{
    canonical_identity, NativeReadPlanRef, ReadOperation, ReadOperationPlan, TargetSelector,
};

use super::{ActivityDefinition, ActivityProof, RuntimeError};

pub(super) fn validate(
    plan: &ReadOperationPlan,
    activity: &ActivityDefinition,
    proof: &ActivityProof,
) -> Result<(), RuntimeError> {
    plan.validate().map_err(|_| RuntimeError::InvalidOutput)?;
    let Some(TargetSelector::Block { range, view_id }) = activity.subject.target() else {
        return Err(RuntimeError::InvalidOutput);
    };
    let root = plan
        .operations
        .iter()
        .find(|node| node.id == plan.root_operation_id)
        .ok_or(RuntimeError::InvalidOutput)?;
    if root.output_range != *range {
        return Err(RuntimeError::InvalidOutput);
    }
    let receipt = proof.read_receipt().ok_or(RuntimeError::InvalidOutput)?;
    if plan.target_id
        != (TargetSelector::Block {
            view_id: plan.view_id.clone(),
            range: *range,
        })
        .identity()
        .map_err(|_| RuntimeError::InvalidOutput)?
    {
        return Err(RuntimeError::InvalidOutput);
    }
    if plan.view_id != *view_id {
        let [physical] = plan.operations.as_slice() else {
            return Err(RuntimeError::InvalidOutput);
        };
        let ReadOperation::ReadBackingRange { backing, .. } = &physical.operation else {
            return Err(RuntimeError::InvalidOutput);
        };
        if backing.capture.source != receipt.source_revision
            || canonical_identity("registered-backing-view-v1", &backing.capture.source)?
                != plan.view_id
            || canonical_identity("registered-source-view-v1", &backing.capture)? != *view_id
        {
            return Err(RuntimeError::InvalidOutput);
        }
    }
    if receipt.native_trace.as_ref().is_some_and(|trace| {
        !NativeReadPlanRef::from_plan(plan).is_ok_and(|selected| selected == trace.selected_plan)
    }) {
        return Err(RuntimeError::InvalidOutput);
    }
    for operation in &plan.operations {
        if let ReadOperation::ReadBackingRange { backing, .. } = &operation.operation {
            if !receipt
                .dependency_revisions
                .contains(&backing.capture.source)
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        if let ReadOperation::NativeRange { capture, .. } = &operation.operation {
            if capture.source != receipt.source_revision
                || !receipt.dependency_revisions.contains(&capture.source)
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
    }
    Ok(())
}
