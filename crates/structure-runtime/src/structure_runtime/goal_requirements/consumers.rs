use domain::structure::{CapabilityRef, TargetCoverage, TargetSelector};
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
