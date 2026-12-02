use domain::structure::{CapabilityRef, StructureRequest, TargetCoverage, TargetSelector};
use source_kernel::source_runtime::namespace_snapshot::FILE_NAMESPACE_PROJECTION;

use super::super::{ActivityDefinition, RuntimeError};

pub(in crate::structure_runtime) fn analysis_applies(
    definition: &ActivityDefinition,
    target: &TargetSelector,
) -> Result<bool, RuntimeError> {
    if let Some(selector) = definition.subject.target() {
        return Ok(selector == target);
    }
    if definition.work.adapter_id != super::super::native_processing::NATIVE_PROCESSING_ADAPTER {
        return Ok(false);
    }
    let input: CapabilityRef = serde_json::from_value(
        definition
            .parameters
            .get("input")
            .cloned()
            .ok_or(RuntimeError::InvalidDefinition)?,
    )
    .map_err(|_| RuntimeError::InvalidDefinition)?;
    input
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    Ok(namespace_matches(target, &input))
}

pub(super) fn namespace_matches(target: &TargetSelector, input: &CapabilityRef) -> bool {
    let (
        TargetSelector::Namespace {
            view_id,
            namespace_snapshot,
            root_id,
            query,
        },
        TargetCoverage::Namespace(coverage),
    ) = (target, &input.coverage)
    else {
        return false;
    };
    view_id == &input.view_id
        && namespace_snapshot == &coverage.context.version.native_value
        && root_id == &coverage.root_id
        && query.filters.is_empty()
        && query.cursor.is_none()
        && query.fields.len() == 1
        && query.fields.contains(FILE_NAMESPACE_PROJECTION)
        && matches!(&query.ordering,
            domain::structure::NamespaceOrdering::Native { ordering_id }
                if ordering_id == &coverage.ordering_id)
}

pub(in crate::structure_runtime) fn analysis_consumer(
    request: &StructureRequest,
    definition: &ActivityDefinition,
    consumer: &str,
) -> Result<bool, RuntimeError> {
    if let Some(target) = request
        .targets
        .iter()
        .find(|target| target.identity().is_ok_and(|id| id == consumer))
    {
        return analysis_applies(definition, target);
    }
    if definition
        .subject
        .identity()
        .map_err(|_| RuntimeError::InvalidDefinition)?
        == consumer
    {
        return Ok(true);
    }
    if request.targets.is_empty() {
        let source = if let Some(capture) = definition.subject.source() {
            Some(capture.source.clone())
        } else {
            definition
                .parameters
                .get("source")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|_| RuntimeError::InvalidDefinition)?
        };
        for capture in &request.source_scope {
            if source.as_ref() == Some(&capture.source)
                && domain::structure::canonical_identity("source-capture-v1", capture)? == consumer
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
