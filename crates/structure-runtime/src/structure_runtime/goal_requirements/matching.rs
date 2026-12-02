use domain::{
    structure::{canonical_identity, StructureGoalFailure, TargetCoverage, TargetSelector},
    DataSourcePlatform,
};

use super::super::RuntimeError;
use super::completion::GoalContext;

pub(super) fn namespace_scope(context: &GoalContext<'_>, consumer: &str) -> Option<bool> {
    let target = context
        .request
        .targets
        .iter()
        .find(|target| target.identity().is_ok_and(|id| id == consumer))?;
    let TargetSelector::Namespace {
        view_id,
        namespace_snapshot,
        root_id,
        query,
    } = target
    else {
        return Some(false);
    };
    let mut known = false;
    for entry in context
        .capabilities
        .entries()
        .filter(|entry| &entry.capability.view_id == view_id)
    {
        let TargetCoverage::Namespace(coverage) = &entry.capability.coverage else {
            continue;
        };
        known = true;
        if root_id == &coverage.root_id
            && namespace_snapshot == &coverage.context.version.native_value
            && query.filters.is_empty()
            && query.cursor.is_none()
            && query.fields.len() == 1
            && query.fields.contains(
                source_kernel::source_runtime::namespace_snapshot::FILE_NAMESPACE_PROJECTION,
            )
            && matches!(&query.ordering, domain::structure::NamespaceOrdering::Native { ordering_id } if ordering_id == &coverage.ordering_id)
        {
            return Some(true);
        }
    }
    known.then_some(false)
}

pub(super) fn platform(
    context: &GoalContext<'_>,
    consumer: &str,
) -> Result<Option<DataSourcePlatform>, RuntimeError> {
    let target = context
        .request
        .targets
        .iter()
        .find(|target| target.identity().is_ok_and(|id| id == consumer));
    let mut platforms = std::collections::BTreeSet::new();
    for entry in context.capabilities.entries() {
        let mut belongs = target.is_some_and(|target| target.view_id() == entry.capability.view_id);
        if target.is_none() {
            for capture in context.captures.values() {
                if canonical_identity("source-capture-v1", capture)? == consumer {
                    belongs |= canonical_identity("registered-source-view-v1", capture)?
                        == entry.capability.view_id
                        || canonical_identity("native-source-view-v1", capture)?
                            == entry.capability.view_id
                        || entry.native_roles.contains(&canonical_identity(
                            "registered-derived-capture-v1",
                            capture,
                        )?);
                }
            }
        }
        if belongs {
            for platform in [
                DataSourcePlatform::Windows,
                DataSourcePlatform::Linux,
                DataSourcePlatform::Android,
                DataSourcePlatform::Unknown,
            ] {
                if entry
                    .native_roles
                    .contains(&format!("native-platform-{}", platform.as_storage_str()))
                {
                    platforms.insert(platform.as_storage_str());
                }
            }
        }
    }
    if platforms.len() > 1 {
        return Err(RuntimeError::InvalidOutput);
    }
    platforms
        .into_iter()
        .next()
        .map(|value| {
            DataSourcePlatform::from_storage_str(Some(value))
                .map_err(|_| RuntimeError::InvalidOutput)
        })
        .transpose()
}

pub(super) fn missing_namespace() -> StructureGoalFailure {
    StructureGoalFailure::Target {
        failure: domain::structure::TargetFailure::MissingCapabilities {
            capabilities: std::collections::BTreeSet::from([
                domain::structure::CapabilityKind::Namespace,
            ]),
        },
    }
}

pub(super) fn missing_profile(
    request: &domain::structure::StructureRequest,
    profile: &str,
) -> Result<StructureGoalFailure, RuntimeError> {
    let plan = super::validate_analysis_profiles(&request.goals, &request.analysis_profiles)?;
    if plan
        .native
        .is_some_and(|native| native.profile_id() == profile)
    {
        return Ok(missing_namespace());
    }
    let layer = plan
        .layers
        .iter()
        .find(|layer| layer.id() == profile)
        .ok_or(RuntimeError::InvalidDefinition)?;
    Ok(StructureGoalFailure::Target {
        failure: domain::structure::TargetFailure::MissingCapabilities {
            capabilities: layer.required_capability_kinds(),
        },
    })
}

pub(super) fn analysis_consumer(
    context: &GoalContext<'_>,
    definition: &super::super::ActivityDefinition,
    consumer: &str,
) -> Result<bool, RuntimeError> {
    if let Some(target) = context
        .request
        .targets
        .iter()
        .find(|target| target.identity().is_ok_and(|id| id == consumer))
    {
        return super::native_scope::analysis_for_target(
            context.request,
            definition,
            target,
            context.capabilities,
            &context.captures,
        );
    }
    if super::analysis_consumer(context.request, definition, consumer)? {
        return Ok(true);
    }
    if !context.request.targets.is_empty() {
        return Ok(false);
    }
    let Some(capture) = context.captures.get(consumer) else {
        return Ok(false);
    };
    let Some(source) = definition.parameters.get("source") else {
        return Ok(false);
    };
    let source: domain::structure::SourceRevisionRef =
        serde_json::from_value(source.clone()).map_err(|_| RuntimeError::InvalidDefinition)?;
    Ok(source == capture.source)
}
