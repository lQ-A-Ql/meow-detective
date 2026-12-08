use std::collections::BTreeSet;

use domain::structure::{canonical_identity, StructureGoal};

use super::super::RuntimeError;
use super::completion::GoalContext;

pub(super) fn analysis_consumers(
    context: &GoalContext<'_>,
    consumers: &BTreeSet<String>,
    profile: &str,
) -> Result<BTreeSet<String>, RuntimeError> {
    if !context.request.targets.is_empty()
        || !context.request.goals.contains(&StructureGoal::Inventory)
    {
        return Ok(consumers.clone());
    }
    let mut applicable = context
        .report
        .goal_results
        .iter()
        .filter(|result| {
            result.goal == StructureGoal::Analyze
                && result.profile_id.as_deref() == Some(profile)
                && consumers.contains(&result.consumer_id)
        })
        .map(|result| result.consumer_id.clone())
        .collect::<BTreeSet<_>>();
    for consumer in consumers {
        if profile == "native-import"
            && !super::default_metadata::applicable(context, consumer)?.is_empty()
        {
            applicable.insert(consumer.clone());
        }
        if matches!(
            profile,
            "native-import"
                | "native-artifacts"
                | "native-plugins"
                | "native-timeline"
                | "native-search"
        ) {
            for entry in context
                .capabilities
                .entries()
                .filter(|entry| entry.native_roles.contains("native-catalog-namespace"))
            {
                let binding = super::super::BindingContext {
                    request: context.request,
                    changed: entry,
                    capabilities: context.capabilities,
                    admitted_captures: context.captures,
                    source_queries: None,
                };
                let capture = binding.source_capture_for_view(&entry.capability.view_id)?;
                if capture.is_some_and(|capture| {
                    canonical_identity("source-capture-v1", capture).is_ok_and(|id| &id == consumer)
                }) {
                    applicable.insert(consumer.clone());
                }
            }
        } else {
            for (_, definition) in context.dag.definitions() {
                if definition.work.adapter_id == profile
                    && super::matching::analysis_consumer(context, definition, consumer)?
                {
                    applicable.insert(consumer.clone());
                }
            }
        }
    }
    Ok(applicable)
}
