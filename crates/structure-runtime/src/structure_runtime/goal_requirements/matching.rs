use domain::{
    structure::{canonical_identity, StructureGoalFailure, TargetCoverage, TargetSelector},
    DataSourcePlatform,
};

use super::super::RuntimeError;
use super::completion::GoalContext;

pub(super) fn namespace_scope(
    context: &GoalContext<'_>,
    consumer: &str,
) -> Result<Option<bool>, RuntimeError> {
    let Some(target) = context.identity.target(consumer) else {
        return Ok(None);
    };
    if !matches!(target, TargetSelector::Namespace { .. }) {
        return Ok(Some(false));
    }
    let archived = super::archived::namespace(context, consumer)?;
    let mut known = false;
    for entry in context
        .capabilities
        .entries()
        .chain(archived.iter())
        .filter(|entry| entry.capability.view_id == target.view_id())
    {
        if !matches!(entry.capability.coverage, TargetCoverage::Namespace(_)) {
            continue;
        }
        known = true;
        if super::consumers::namespace_matches(target, &entry.capability) {
            return Ok(Some(true));
        }
    }
    Ok(known.then_some(false))
}

pub(super) fn platform(
    context: &GoalContext<'_>,
    consumer: &str,
) -> Result<Option<DataSourcePlatform>, RuntimeError> {
    let target = context.identity.target(consumer);
    let mut platforms = std::collections::BTreeSet::new();
    let archived = super::archived::namespace(context, consumer)?;
    for entry in context.capabilities.entries().chain(archived.iter()) {
        let mut belongs = target.is_some_and(|target| target.view_id() == entry.capability.view_id);
        if target.is_none() {
            if let Some(capture) = context.captures.get(consumer) {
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
    plan: &super::AnalysisRegistrationRequirements,
    profile: &str,
) -> Result<StructureGoalFailure, RuntimeError> {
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
    work_key: &str,
    definition: &super::super::ActivityDefinition,
    consumer: &str,
) -> Result<bool, RuntimeError> {
    if let Some(target) = context.identity.target(consumer) {
        if super::native_scope::analysis_for_target(
            context.request,
            definition,
            target,
            context.capabilities,
            context.captures,
        )? {
            return Ok(true);
        }
        if !context.request.analysis_profiles.contains("native-import")
            || !context
                .profiles
                .layers
                .iter()
                .any(|profile| profile.id() == definition.work.adapter_id)
            || definition.work.operation_id != "analyze-published-native-state"
        {
            return Ok(false);
        }
        let Some(source) = context.identity.parameter_source(work_key)? else {
            return Ok(false);
        };
        if !context
            .captures
            .values()
            .any(|capture| &capture.source == source)
        {
            return Ok(false);
        }
        if context
            .bindings
            .has_analysis_target_binding(work_key, consumer, definition)
        {
            return Ok(true);
        }
        // A replay can rebuild the exact binding from an already archived native
        // input without restoring an evicted capability or widening its scope.
        let Some(namespace) = super::archived::namespace(context, consumer)? else {
            return Ok(false);
        };
        if !super::consumers::namespace_matches(target, &namespace.capability) {
            return Ok(false);
        }
        let binding = super::super::BindingContext {
            request: context.request,
            changed: &namespace,
            capabilities: context.capabilities,
            admitted_captures: context.captures,
            source_queries: None,
        };
        return Ok(binding
            .source_capture_for_view(&namespace.capability.view_id)?
            .is_some_and(|capture| &capture.source == source));
    }
    if context.identity.analysis_consumer(work_key, consumer)? {
        return Ok(true);
    }
    if !context.request.targets.is_empty() {
        return Ok(false);
    }
    let Some(capture) = context.captures.get(consumer) else {
        return Ok(false);
    };
    let Some(source) = context.identity.parameter_source(work_key)? else {
        return Ok(false);
    };
    Ok(source == &capture.source)
}
