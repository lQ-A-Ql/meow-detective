use std::collections::BTreeSet;

use domain::structure::{
    CancellationScope, StructureGoal, StructureGoalFailure, StructureGoalResult, StructureRequest,
    TargetFailure, TargetSelector, TargetStatus,
};

use super::super::{
    frontier::CapabilityIndex, target_control::DemandPlan, ActivityDag, ExecutableRegistry,
    RuntimeError, RuntimeReport, RuntimeStart,
};
use super::{outputs, validate_analysis_profiles, AnalysisRegistrationRequirements};

pub(super) struct GoalContext<'a> {
    pub start: &'a RuntimeStart<'a>,
    pub finalizing: bool,
    pub profiles: AnalysisRegistrationRequirements,
    pub request: &'a StructureRequest,
    pub registry: &'a ExecutableRegistry,
    pub dag: &'a ActivityDag,
    pub capabilities: &'a CapabilityIndex,
    pub plan: &'a DemandPlan,
    pub report: &'a RuntimeReport,
    pub request_consumer_id: String,
    pub captures: &'a std::collections::BTreeMap<String, domain::structure::SourceCaptureRef>,
}

pub(in crate::structure_runtime) fn collect(
    start: &RuntimeStart<'_>,
    dag: &ActivityDag,
    capabilities: &CapabilityIndex,
    plan: &DemandPlan,
    report: &RuntimeReport,
    captures: &std::collections::BTreeMap<String, domain::structure::SourceCaptureRef>,
    finalizing: bool,
) -> Result<Vec<StructureGoalResult>, RuntimeError> {
    let request = start.request;
    let profiles = validate_analysis_profiles(&request.goals, &request.analysis_profiles)?;
    let context = GoalContext {
        start,
        finalizing,
        profiles,
        request,
        registry: start.registry,
        dag,
        capabilities,
        plan,
        report,
        request_consumer_id: if request.goals.contains(&StructureGoal::Analyze) {
            start
                .submission
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?
        } else {
            String::new()
        },
        captures,
    };
    let mut results = Vec::new();
    let mut bytes = 0u64;
    let consumers = consumers(&context);
    for &goal in &request.goals {
        if goal == StructureGoal::Analyze {
            for profile in &request.analysis_profiles {
                let selected =
                    super::applicability::analysis_consumers(&context, &consumers, profile)?;
                if selected.is_empty() {
                    let mut result =
                        outputs::empty(&context.request_consumer_id, goal, Some(profile));
                    outputs::fail(
                        &mut result,
                        super::matching::missing_profile(&context.profiles, profile)?,
                        TargetStatus::NeedsEvidence,
                    );
                    append(&mut results, &mut bytes, request, outputs::finish(result)?)?;
                } else {
                    for consumer in selected {
                        append(
                            &mut results,
                            &mut bytes,
                            request,
                            super::analysis::evaluate(&context, &consumer, profile)?,
                        )?;
                    }
                }
            }
        } else {
            for consumer in &consumers {
                append(
                    &mut results,
                    &mut bytes,
                    request,
                    evaluate(&context, consumer, goal)?,
                )?;
            }
        }
    }
    for archived in &report.goal_results {
        if archived.goal != StructureGoal::Analyze
            || plan.cancelled_targets.contains(&archived.consumer_id)
        {
            super::super::window_archive::merge_goal(&mut results, archived.clone());
        }
    }
    Ok(results)
}

fn append(
    results: &mut Vec<StructureGoalResult>,
    bytes: &mut u64,
    request: &StructureRequest,
    result: StructureGoalResult,
) -> Result<(), RuntimeError> {
    let length = serde_json::to_vec(&result)
        .map_err(|_| RuntimeError::InvalidOutput)?
        .len() as u64;
    *bytes = bytes.checked_add(length).ok_or(RuntimeError::Capacity)?;
    if *bytes > request.resource_policy.bytes {
        return Err(RuntimeError::Capacity);
    }
    results.push(result);
    Ok(())
}

fn consumers(context: &GoalContext<'_>) -> BTreeSet<String> {
    if !context.request.targets.is_empty() {
        return context
            .plan
            .active_targets
            .union(&context.plan.cancelled_targets)
            .cloned()
            .collect();
    }
    let mut sources = BTreeSet::new();
    for id in context.captures.keys() {
        if context.plan.active_targets.contains(id) || context.plan.cancelled_targets.contains(id) {
            sources.insert(id.clone());
        }
    }
    if sources.is_empty() {
        sources.extend(context.plan.active_targets.iter().cloned());
        sources.extend(context.plan.cancelled_targets.iter().cloned());
    }
    sources
}

pub(super) fn cancelled(context: &GoalContext<'_>, result: &mut StructureGoalResult) -> bool {
    if context.plan.cancelled_targets.contains(&result.consumer_id) {
        outputs::fail(
            result,
            StructureGoalFailure::Target {
                failure: TargetFailure::Cancelled {
                    scope: CancellationScope::Target,
                },
            },
            TargetStatus::Cancelled,
        );
        return true;
    }
    false
}

fn evaluate(
    context: &GoalContext<'_>,
    consumer: &str,
    goal: StructureGoal,
) -> Result<StructureGoalResult, RuntimeError> {
    let mut result = outputs::empty(consumer, goal, None);
    if cancelled(context, &mut result) {
        return outputs::finish(result);
    }
    for activity in &context.report.activities {
        let definition = context
            .dag
            .get(&activity.work_key)
            .ok_or(RuntimeError::InvalidOutput)?;
        if !belongs(context, definition, consumer)? || !supports(context, definition, goal)? {
            continue;
        }
        outputs::record(
            activity,
            context
                .report
                .unavailable_activities
                .get(&activity.work_key),
            &mut result,
        )?;
        if context
            .report
            .native_results
            .get(&activity.work_key)
            .is_some_and(|native| native.source_complete() == Some(false))
            || context.report.target_results.iter().any(|target| {
                target.target_id == activity.target_id && target.status != TargetStatus::Verified
            })
        {
            outputs::fail(
                &mut result,
                StructureGoalFailure::IncompleteOutput,
                TargetStatus::NeedsEvidence,
            );
        }
    }
    if result.work_keys.is_empty() {
        missing_goal(context, &mut result);
    }
    outputs::finish(result)
}

impl RuntimeReport {
    pub fn goal_completion_metadata(
        &self,
    ) -> Result<domain::structure::StructureGoalReport, RuntimeError> {
        domain::structure::StructureGoalReport::new(self.goal_results.clone())
            .map_err(|_| RuntimeError::InvalidOutput)
    }

    pub fn goals_complete(&self) -> bool {
        !self.goal_results.is_empty()
            && self
                .goal_results
                .iter()
                .all(|result| result.status == TargetStatus::Verified)
    }

    pub fn has_verified_goals(&self) -> bool {
        self.goal_results.iter().any(|result| {
            matches!(
                result.status,
                TargetStatus::Verified | TargetStatus::Partial
            ) && !result.evidence_ids.is_empty()
        })
    }
}

fn belongs(
    context: &GoalContext<'_>,
    definition: &super::super::ActivityDefinition,
    consumer: &str,
) -> Result<bool, RuntimeError> {
    if definition
        .subject
        .identity()
        .map_err(|_| RuntimeError::InvalidDefinition)?
        == consumer
        || context
            .plan
            .work_consumers
            .get(&definition.key()?)
            .is_some_and(|ids| ids.contains(consumer))
    {
        return Ok(true);
    }
    let key = definition.key()?;
    if let Some(native) = context.report.native_results.get(&key) {
        return Ok(domain::structure::canonical_identity(
            "source-capture-v1",
            native.source_capture(),
        )? == consumer);
    }
    super::analysis_consumer(context.request, definition, consumer)
}

fn supports(
    context: &GoalContext<'_>,
    definition: &super::super::ActivityDefinition,
    goal: StructureGoal,
) -> Result<bool, RuntimeError> {
    let key = definition.key()?;
    let identity = definition
        .subject
        .identity()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let target = definition.subject.target();
    Ok(match goal {
        StructureGoal::Inventory => {
            context
                .report
                .native_results
                .get(&key)
                .is_some_and(|native| {
                    native.source_complete().is_some()
                        || matches!(native, super::super::NativeActivityResult::Observation(_))
                })
                || (definition.stage == domain::structure::StructureStage::ReadVerification
                    && context
                        .report
                        .target_results
                        .iter()
                        .any(|result| result.target_id == identity))
                || context
                    .report
                    .analysis_results
                    .get(&key)
                    .is_some_and(|result| {
                        result.profile_id == definition.work.adapter_id
                            && matches!(
                                result.profile_id.as_str(),
                                "ceph-osd-metadata"
                                    | "cephfs-namespace"
                                    | "kubernetes-metadata"
                                    | "guest-linux-artifacts"
                            )
                    })
        }
        StructureGoal::NamespaceQuery => {
            matches!(
                target,
                Some(TargetSelector::Namespace { .. } | TargetSelector::File { .. })
            ) && matches!(
                context.report.native_results.get(&key),
                Some(super::super::NativeActivityResult::Namespace(_))
            )
        }
        StructureGoal::RangeRead | StructureGoal::DeepVerify => {
            matches!(target, Some(TargetSelector::Block { .. }))
                && definition.work.operation_id == "complete-block-target"
                || matches!(context.report.native_results.get(&key), Some(super::super::NativeActivityResult::Namespace(result)) if result.verify_content)
        }
        _ => false,
    })
}

fn missing_goal(context: &GoalContext<'_>, result: &mut StructureGoalResult) {
    if let Some(target) = context
        .report
        .target_results
        .iter()
        .find(|target| target.target_id == result.consumer_id)
    {
        if let Some(failure) = &target.error {
            outputs::fail(
                result,
                StructureGoalFailure::Target {
                    failure: failure.clone(),
                },
                target.status,
            );
            return;
        }
    }
    outputs::fail(
        result,
        StructureGoalFailure::UnsupportedGoal,
        TargetStatus::UnsupportedFeature,
    );
}
