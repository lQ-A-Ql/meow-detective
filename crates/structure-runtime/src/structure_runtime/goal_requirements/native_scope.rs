use std::collections::BTreeMap;

use domain::structure::{CapabilityKind, SourceCaptureRef, StructureRequest, TargetSelector};

use super::super::{frontier::CapabilityIndex, ActivityDefinition, BindingContext, RuntimeError};

pub(super) fn namespace_capture(
    request: &StructureRequest,
    target: &TargetSelector,
    capabilities: &CapabilityIndex,
    captures: &BTreeMap<String, SourceCaptureRef>,
) -> Result<Option<SourceCaptureRef>, RuntimeError> {
    for entry in capabilities.entries().filter(|entry| {
        entry.capability.kind == CapabilityKind::Namespace
            && entry
                .native_roles
                .contains(super::super::native_catalog::NATIVE_CATALOG_NAMESPACE_ROLE)
            && super::consumers::namespace_matches(target, &entry.capability)
    }) {
        let binding = BindingContext {
            request,
            changed: entry,
            capabilities,
            admitted_captures: captures,
            source_queries: None,
        };
        if let Some(capture) = binding.source_capture_for_view(&entry.capability.view_id)? {
            return Ok(Some(capture.clone()));
        }
    }
    Ok(None)
}

pub(in crate::structure_runtime) fn selects_native_namespace(
    context: &BindingContext<'_>,
    capture: &SourceCaptureRef,
) -> Result<bool, RuntimeError> {
    if !context.request.analysis_profiles.contains("native-import") {
        return Ok(false);
    }
    for target in &context.request.targets {
        if !context.target_selected(target) {
            continue;
        }
        if namespace_capture(
            context.request,
            target,
            context.capabilities,
            context.admitted_captures,
        )?
        .as_ref()
            == Some(capture)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(in crate::structure_runtime) fn analysis_for_target(
    request: &StructureRequest,
    definition: &ActivityDefinition,
    target: &TargetSelector,
    capabilities: &CapabilityIndex,
    captures: &BTreeMap<String, SourceCaptureRef>,
) -> Result<bool, RuntimeError> {
    if super::consumers::analysis_applies(definition, target)? {
        return Ok(true);
    }
    let plan = super::validate_analysis_profiles(&request.goals, &request.analysis_profiles)?;
    if !request.analysis_profiles.contains("native-import")
        || !plan
            .layers
            .iter()
            .any(|profile| profile.id() == definition.work.adapter_id)
        || definition.work.operation_id != "analyze-published-native-state"
    {
        return Ok(false);
    }
    let Some(capture) = namespace_capture(request, target, capabilities, captures)? else {
        return Ok(false);
    };
    let source: domain::structure::SourceRevisionRef = serde_json::from_value(
        definition
            .parameters
            .get("source")
            .cloned()
            .ok_or(RuntimeError::InvalidDefinition)?,
    )
    .map_err(|_| RuntimeError::InvalidDefinition)?;
    Ok(source == capture.source)
}

pub(super) fn consumer_capture(
    context: &super::completion::GoalContext<'_>,
    consumer: &str,
) -> Result<Option<SourceCaptureRef>, RuntimeError> {
    if let Some(capture) = context.captures.get(consumer) {
        return Ok(Some(capture.clone()));
    }
    if let Some(target) = context
        .request
        .targets
        .iter()
        .find(|target| target.identity().is_ok_and(|id| id == consumer))
    {
        if let Some(capture) = namespace_capture(
            context.request,
            target,
            context.capabilities,
            &context.captures,
        )? {
            return Ok(Some(capture));
        }
    }
    for entry in context
        .capabilities
        .entries()
        .filter(|entry| entry.capability.target_id == consumer)
    {
        let binding = BindingContext {
            request: context.request,
            changed: entry,
            capabilities: context.capabilities,
            admitted_captures: &context.captures,
            source_queries: None,
        };
        if let Some(capture) = binding.source_capture_for_view(&entry.capability.view_id)? {
            return Ok(Some(capture.clone()));
        }
    }
    Ok(None)
}
