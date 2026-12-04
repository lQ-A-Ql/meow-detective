use domain::structure::{canonical_identity, TargetCoverage};

use super::super::{LayerAnalysisProfile, RuntimeError};
use super::{completion::GoalContext, validate_analysis_profiles};

pub(super) fn has_namespace(
    context: &GoalContext<'_>,
    consumer: &str,
) -> Result<bool, RuntimeError> {
    if let Some(target) = context
        .request
        .targets
        .iter()
        .find(|target| target.identity().is_ok_and(|id| id == consumer))
    {
        return Ok(super::native_scope::namespace_capture(
            context.request,
            target,
            context.capabilities,
            &context.captures,
        )?
        .is_some());
    }
    for entry in context.capabilities.entries().filter(|entry| {
        entry
            .native_roles
            .contains(super::super::native_catalog::NATIVE_CATALOG_NAMESPACE_ROLE)
    }) {
        let binding = super::super::BindingContext {
            request: context.request,
            changed: entry,
            capabilities: context.capabilities,
            admitted_captures: &context.captures,
            source_queries: None,
        };
        if let Some(capture) = binding.source_capture_for_view(&entry.capability.view_id)? {
            if canonical_identity("source-capture-v1", capture)? == consumer {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(super) fn applicable(
    context: &GoalContext<'_>,
    consumer: &str,
) -> Result<Vec<LayerAnalysisProfile>, RuntimeError> {
    let Some(capture) = super::native_scope::consumer_capture(context, consumer)? else {
        return Ok(Vec::new());
    };
    let plan =
        validate_analysis_profiles(&context.request.goals, &context.request.analysis_profiles)?;
    let mut profiles = Vec::new();
    for profile in plan
        .layers
        .into_iter()
        .filter(|profile| *profile != LayerAnalysisProfile::GuestLinuxArtifacts)
    {
        for entry in context.capabilities.entries().filter(|entry| {
            entry.native_roles.contains(profile.id())
                || (profile == LayerAnalysisProfile::CephOsdMetadata
                    && entry.capability.kind == domain::structure::CapabilityKind::MemberMetadata
                    && (entry
                        .native_roles
                        .contains(super::super::native_ceph::NATIVE_CEPH_PUBLISHED_ROLE)
                        || entry
                            .native_roles
                            .contains(super::super::native_ceph::NATIVE_CEPH_SOURCE_ROLE)))
        }) {
            let (coverage, root) = match &entry.capability.coverage {
                TargetCoverage::Namespace(coverage) => {
                    (&coverage.context, coverage.root_id.as_str())
                }
                _ => continue,
            };
            if canonical_identity(
                "analysis-source-view-v1",
                &(&capture, profile.id(), root, &coverage.version.native_value),
            )? == entry.capability.view_id
                || (profile == LayerAnalysisProfile::CephOsdMetadata
                    && canonical_identity("native-source-view-v1", &capture)?
                        == entry.capability.view_id)
            {
                profiles.push(profile);
                break;
            }
        }
    }
    Ok(profiles)
}
