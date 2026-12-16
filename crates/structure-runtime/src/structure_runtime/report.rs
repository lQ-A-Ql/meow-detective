use std::{collections::BTreeMap, sync::Arc};

use domain::structure::{ActivityState, TargetResult};
use persistence_sqlite::repositories::structure_activity_repo::StructureActivityRepo;

use super::{
    ActivityDag, ActivityProof, LayerAnalysisResult, RuntimeError, RuntimeReport, RuntimeStart,
};

pub(super) struct ReportContext<'a> {
    pub start: &'a RuntimeStart<'a>,
    pub activity_run_id: &'a str,
    pub dag: &'a ActivityDag,
    pub states: &'a BTreeMap<String, ActivityState>,
    pub proofs: &'a BTreeMap<String, Arc<ActivityProof>>,
    pub results: BTreeMap<String, TargetResult>,
    pub analysis_results: BTreeMap<String, LayerAnalysisResult>,
    pub native_results: BTreeMap<String, super::NativeActivityResult>,
    pub read_plans: BTreeMap<String, domain::structure::ReadOperationPlan>,
    pub pending_bindings: usize,
}

pub(super) fn collect(mut context: ReportContext<'_>) -> Result<RuntimeReport, RuntimeError> {
    let mut unavailable_activities = BTreeMap::new();
    let repository = StructureActivityRepo::new(&*context.start.connection);
    let activities = context
        .states
        .keys()
        .map(|key| {
            let activity = repository
                .get(&context.start.request.case_id, context.activity_run_id, key)?
                .ok_or(RuntimeError::LostOwner)?;
            if activity.attempt_id != context.start.owner.attempt_id
                || activity.owner_id != context.start.owner.owner_id
                || Some(&activity.state) != context.states.get(key)
            {
                return Err(RuntimeError::LostOwner);
            }
            Ok(activity)
        })
        .collect::<Result<Vec<_>, RuntimeError>>()?;
    super::report_availability::refresh(&mut context, &mut unavailable_activities)?;
    let publication_guards = context
        .states
        .iter()
        .filter(|(_, state)| **state == ActivityState::Succeeded)
        .filter(|(key, _)| !unavailable_activities.contains_key(*key))
        .filter_map(|(key, _)| {
            context.proofs.get(key).map(|proof| {
                let guard = proof.publication_guard();
                (guard.window_identity(), guard)
            })
        })
        .collect();
    Ok(RuntimeReport {
        activity_count: activities.len() as u64,
        failed_activity_count: activities
            .iter()
            .filter(|activity| {
                matches!(
                    activity.state,
                    ActivityState::Failed | ActivityState::Blocked | ActivityState::Cancelled
                )
            })
            .count() as u64,
        resident_window: Default::default(),
        run_id: context.activity_run_id.into(),
        activities,
        unavailable_activities,
        publication_guards,
        activity_stages: context
            .dag
            .definitions()
            .map(|(key, definition)| (key.clone(), definition.stage))
            .collect(),
        target_results: context.results.into_values().collect(),
        goal_results: Vec::new(),
        analysis_results: context.analysis_results,
        native_results: context.native_results,
        read_plans: context.read_plans,
        pending_bindings: context.pending_bindings,
    })
}
