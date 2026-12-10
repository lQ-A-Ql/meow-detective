use std::collections::BTreeSet;

use domain::structure::{canonical_identity, StructureGoal};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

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
        if context.finalizing
            && profile == "native-import"
            && context.captures.contains_key(consumer)
            && !published_storage_member(context, consumer)?
        {
            applicable.insert(consumer.clone());
        }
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
            for (key, definition) in context.dag.definitions() {
                if definition.work.adapter_id == profile
                    && super::matching::analysis_consumer(context, key, definition, consumer)?
                {
                    applicable.insert(consumer.clone());
                }
            }
        }
    }
    Ok(applicable)
}

fn published_storage_member(
    context: &GoalContext<'_>,
    consumer: &str,
) -> Result<bool, RuntimeError> {
    if !context.capabilities.entries().any(|entry| {
        entry.capability.target_id == consumer
            && entry
                .native_roles
                .contains(super::super::native_discovery::STORAGE_MEMBER_ROLE)
    }) {
        return Ok(false);
    }
    let capture = context
        .captures
        .get(consumer)
        .ok_or(RuntimeError::InvalidDefinition)?;
    let storage = DataSourceRepo::new(context.start.connection)
        .find_storage(&domain::DataSourceId(capture.source.source_id.clone()))?
        .ok_or(RuntimeError::InvalidOutput)?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Ok(false);
    }
    let revisions = SourceRevisionRepo::new(context.start.connection);
    revisions
        .require_current(&capture.source)
        .map_err(super::super::native_catalog::catalog_database_error)?;
    let content = revisions
        .find_revision(&capture.source)?
        .ok_or(RuntimeError::InvalidOutput)?;
    if content.acquisition_id != capture.acquisition_id {
        return Err(RuntimeError::conflicted(
            domain::structure::ConflictReason::InputChanged,
        ));
    }
    Ok(true)
}
