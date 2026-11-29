use std::{collections::BTreeMap, sync::Arc};

use domain::structure::{ActivityState, TargetResult};
use persistence_sqlite::repositories::structure_activity_repo::StructureActivityRepo;

use super::{
    ActivityDag, ActivityProof, LayerAnalysisResult, RuntimeError, RuntimeReport, RuntimeStart,
};

pub(super) struct ReportContext<'a> {
    pub start: &'a RuntimeStart<'a>,
    pub dag: &'a ActivityDag,
    pub states: &'a BTreeMap<String, ActivityState>,
    pub proofs: &'a BTreeMap<String, Arc<ActivityProof>>,
    pub results: BTreeMap<String, TargetResult>,
    pub analysis_results: BTreeMap<String, LayerAnalysisResult>,
    pub read_plans: BTreeMap<String, domain::structure::ReadOperationPlan>,
    pub pending_bindings: usize,
}

pub(super) fn collect(mut context: ReportContext<'_>) -> Result<RuntimeReport, RuntimeError> {
    refresh_availability(&mut context)?;
    let repository = StructureActivityRepo::new(context.start.connection);
    let activities = context
        .states
        .keys()
        .map(|key| {
            let activity = repository
                .get(&context.start.request.case_id, context.start.run_id, key)?
                .ok_or(RuntimeError::LostOwner)?;
            if activity.attempt_id != context.start.attempt_id
                || activity.owner_id != context.start.owner_id
                || Some(&activity.state) != context.states.get(key)
            {
                return Err(RuntimeError::LostOwner);
            }
            Ok(activity)
        })
        .collect::<Result<Vec<_>, RuntimeError>>()?;
    refresh_availability(&mut context)?;
    Ok(RuntimeReport {
        run_id: context.start.run_id.into(),
        activities,
        activity_stages: context
            .dag
            .definitions()
            .map(|(key, definition)| (key.clone(), definition.stage))
            .collect(),
        target_results: context.results.into_values().collect(),
        analysis_results: context.analysis_results,
        read_plans: context.read_plans,
        pending_bindings: context.pending_bindings,
    })
}

fn refresh_availability(context: &mut ReportContext<'_>) -> Result<(), RuntimeError> {
    for (key, proof) in context.proofs {
        if let (Some(definition), Err(error)) = (context.dag.get(key), proof.validate()) {
            let Some(failure) = super::proof_state::proof_failure(&error) else {
                return Err(RuntimeError::Io(error));
            };
            let result = definition.failure_result(failure)?;
            context.results.insert(result.target_id.clone(), result);
            context.analysis_results.remove(key);
            context.read_plans.remove(key);
        }
    }
    Ok(())
}
