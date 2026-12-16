use domain::structure::{canonical_identity, TargetCoverage};

use super::super::{LayerAnalysisProfile, RuntimeError};
use super::completion::GoalContext;

pub(super) fn has_namespace(
    context: &GoalContext<'_>,
    consumer: &str,
) -> Result<bool, RuntimeError> {
    if super::archived::namespace(context, consumer)?.is_some() {
        return Ok(true);
    }
    if let Some(target) = context.identity.target(consumer) {
        return Ok(super::native_scope::namespace_capture(
            context.request,
            target,
            context.capabilities,
            context.captures,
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
            admitted_captures: context.captures,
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
    let plan = &context.profiles;
    let mut producers = super::archived::work(context, consumer, Some("native-import"))
        .map(|stored| {
            let definition = stored?.registration.definition;
            Ok(definition["work"]["adapterId"]
                .as_str()
                .ok_or(RuntimeError::InvalidOutput)?
                .to_owned())
        })
        .collect::<Result<std::collections::BTreeSet<_>, RuntimeError>>()?;
    for activity in &context.report.activities {
        let definition = context
            .dag
            .get(&activity.work_key)
            .ok_or(RuntimeError::InvalidOutput)?;
        if plan
            .layers
            .iter()
            .any(|profile| profile.id() == definition.work.adapter_id)
            && definition.work.operation_id == "analyze-published-native-state"
            && super::matching::analysis_consumer(
                context,
                &activity.work_key,
                definition,
                consumer,
            )?
        {
            producers.insert(definition.work.adapter_id.clone());
        }
    }
    let mut profiles = plan
        .layers
        .iter()
        .copied()
        .filter(|profile| producers.contains(profile.id()))
        .collect::<Vec<_>>();
    let Some(capture) = super::native_scope::consumer_capture(context, consumer)? else {
        return Ok(profiles);
    };
    for profile in plan.layers.iter().copied().filter(|profile| {
        *profile != LayerAnalysisProfile::GuestLinuxArtifacts && !producers.contains(profile.id())
    }) {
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
