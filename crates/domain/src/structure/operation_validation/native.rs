use super::{
    require_inputs, validate_algorithm, validate_digest, validate_range, AddressSpace, BTreeSet,
    OperationInput, OperationModelError, ReadOperation, ReadOperationNode,
};

pub(super) fn validate_operation(operation: &ReadOperation) -> Result<(), OperationModelError> {
    match operation {
        ReadOperation::NativeReplicaComparison {
            copies, algorithm, ..
        } => {
            require_inputs(copies)?;
            validate_algorithm(algorithm)?;
            for copy in copies {
                validate_role(copy, &["replica"])?;
            }
            validate_lengths(copies)?;
        }
        ReadOperation::NativeRecovery {
            direct,
            helpers,
            algorithm,
            ..
        } => {
            require_inputs(helpers)?;
            validate_algorithm(algorithm)?;
            for helper in helpers {
                validate_role(helper, &["data", "p", "q"])?;
            }
            validate_lengths(helpers)?;
            if let Some(direct) = direct {
                validate_role(direct, &["direct", "data"])?;
                if direct.range.length() != helpers[0].range.length() {
                    return Err(OperationModelError::InvalidRange);
                }
            }
        }
        ReadOperation::NativeZero {
            range,
            evidence_sha256,
            ..
        } => {
            validate_range(*range)?;
            validate_digest(evidence_sha256)?;
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn validate_distinct(
    inputs: &[OperationInput],
    error: OperationModelError,
) -> Result<(), OperationModelError> {
    let mut references = BTreeSet::new();
    for input in inputs {
        if !references.insert((&input.operation_id, input.range)) {
            return Err(error);
        }
    }
    Ok(())
}

pub(super) fn validate_input_coordinates(
    node: &ReadOperationNode,
    parent: &ReadOperationNode,
    input: &OperationInput,
) -> Result<(), OperationModelError> {
    if matches!(
        &node.operation,
        ReadOperation::NativeReplicaComparison { .. } | ReadOperation::NativeRecovery { .. }
    ) {
        if input.range != node.output_range {
            return Err(OperationModelError::InvalidRange);
        }
        if parent.output_space != node.output_space {
            return Err(OperationModelError::InvalidOutputSpace);
        }
    }
    Ok(())
}

pub(super) fn validate_output(node: &ReadOperationNode) -> Result<(), OperationModelError> {
    if matches!(
        &node.operation,
        ReadOperation::NativeReplicaComparison { .. }
            | ReadOperation::NativeRecovery { .. }
            | ReadOperation::NativeZero { .. }
    ) && !matches!(
        node.output_space,
        AddressSpace::PhysicalByte
            | AddressSpace::LogicalBlock
            | AddressSpace::File
            | AddressSpace::Object
    ) {
        return Err(OperationModelError::InvalidOutputSpace);
    }
    Ok(())
}

fn validate_role(input: &OperationInput, roles: &[&str]) -> Result<(), OperationModelError> {
    if !roles.contains(&input.role.as_str()) {
        return Err(OperationModelError::InvalidInputRole);
    }
    Ok(())
}

fn validate_lengths(inputs: &[OperationInput]) -> Result<(), OperationModelError> {
    if inputs
        .iter()
        .any(|input| input.range.length() != inputs[0].range.length())
    {
        return Err(OperationModelError::InvalidRange);
    }
    Ok(())
}
