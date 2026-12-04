use domain::structure::{TargetCoverage, TargetFailure, TargetResult, TargetSelector};

pub(in crate::structure_runtime) fn target_result(
    target: &TargetSelector,
    failure: TargetFailure,
) -> Result<TargetResult, super::super::RuntimeError> {
    Ok(TargetResult {
        target_id: target
            .identity()
            .map_err(|_| super::super::RuntimeError::InvalidDefinition)?,
        status: super::super::goal_requirements::failure_status(&failure),
        required_capabilities: [super::super::report_targets::required_capability(target)]
            .into_iter()
            .collect(),
        coverage: TargetCoverage::Unresolved(target.clone()),
        evidence_ids: Default::default(),
        error: Some(failure),
    })
}

impl super::super::coordinator::Coordinator<'_> {
    pub(in crate::structure_runtime) fn binding_goal_results(
        &self,
    ) -> Result<Vec<domain::structure::StructureGoalResult>, super::super::RuntimeError> {
        use super::super::{BindingContext, RuntimeError};
        let mut results = Vec::new();
        if !self.start.request.targets.is_empty() {
            return Ok(results);
        }
        for (id, failure) in &self.target_control.binding_failures {
            let entry = self
                .capabilities
                .get(id)?
                .ok_or(RuntimeError::InvalidDefinition)?;
            let context = BindingContext {
                request: self.start.request,
                changed: entry,
                capabilities: &self.capabilities,
                admitted_captures: &self.authorized_captures,
                source_queries: None,
            };
            let capture = context
                .source_capture_for_view(&entry.capability.view_id)?
                .ok_or(RuntimeError::InvalidDefinition)?;
            let consumer = domain::structure::canonical_identity("source-capture-v1", capture)?;
            for goal in &self.start.request.goals {
                let profiles = if *goal == domain::structure::StructureGoal::Analyze {
                    self.start
                        .request
                        .analysis_profiles
                        .iter()
                        .cloned()
                        .map(Some)
                        .collect()
                } else {
                    vec![None]
                };
                for profile_id in profiles {
                    let result = domain::structure::StructureGoalResult {
                        consumer_id: consumer.clone(),
                        goal: *goal,
                        profile_id,
                        status: super::super::goal_requirements::failure_status(failure),
                        work_keys: Default::default(),
                        evidence_ids: Default::default(),
                        error: Some(domain::structure::StructureGoalFailure::Target {
                            failure: failure.clone(),
                        }),
                    };
                    result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
                    results.push(result);
                }
            }
        }
        Ok(results)
    }
}
