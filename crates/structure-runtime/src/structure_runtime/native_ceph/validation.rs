use std::collections::BTreeSet;

use domain::structure::CapabilityKind;
use source_kernel::source_runtime::SnapshotAnalysisProof;

use super::super::{
    frontier::CapabilityEntry,
    native_discovery::{NativeBindingIndex, NativeInputBinding},
    ActivityDefinition, RuntimeError,
};
use super::NativeCephResult;

pub(super) fn validate_binding(
    result: &NativeCephResult,
    activity: &ActivityDefinition,
    capabilities: &[CapabilityEntry],
    proof: &SnapshotAnalysisProof,
) -> Result<(), RuntimeError> {
    let inputs = result.inputs();
    let valid = match result {
        NativeCephResult::Source { evidence, .. } => {
            activity.subject.source() == Some(&evidence.capture)
        }
        _ => NativeInputBinding::matches_set(inputs, &activity.subject),
    };
    if !valid {
        return Err(RuntimeError::InvalidOutput);
    }
    let index = NativeBindingIndex::new(inputs, &activity.work.input_capability_versions)?;
    let mut captures = BTreeSet::new();
    for input in inputs {
        let capture = &input.capture;
        if !captures.insert((&capture.source, &capture.acquisition_id.0))
            || (input.capability.kind != CapabilityKind::MemberMetadata
                && !(matches!(result, NativeCephResult::CephFs { .. })
                    && input.capability.kind == CapabilityKind::Namespace))
            || input.capture.source.case_id != result.source_capture().source.case_id
        {
            return Err(RuntimeError::InvalidOutput);
        }
    }
    if let NativeCephResult::Rbd(publication) = result {
        if !inputs
            .iter()
            .any(|input| input.capture == publication.plan.anchor)
            || !publication.plan.coverage.is_complete()
        {
            return Err(RuntimeError::InvalidOutput);
        }
    } else if !inputs
        .iter()
        .any(|input| input.capture == *result.source_capture())
    {
        return Err(RuntimeError::InvalidOutput);
    }
    match result {
        NativeCephResult::Source { inputs, evidence }
            if inputs.len() != 1 || inputs[0].capture != evidence.capture =>
        {
            return Err(RuntimeError::InvalidOutput)
        }
        NativeCephResult::Discovery(discovery)
            if discovery.sources.len() != discovery.inputs.len()
                || discovery
                    .sources
                    .iter()
                    .zip(&discovery.inputs)
                    .any(|(source, input)| source.capture != input.capture)
                || discovery.rbd.iter().any(|plan| {
                    !plan.inputs.iter().any(|input| input.capture == plan.anchor)
                        || plan.ceph_scope_id != discovery.ceph_scope_id
                        || plan.inputs.iter().any(|input| !index.contains(input))
                }) =>
        {
            return Err(RuntimeError::InvalidOutput);
        }
        _ => {}
    }
    if capabilities != super::capabilities::expected(result, &activity.scope_id, proof)? {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}
