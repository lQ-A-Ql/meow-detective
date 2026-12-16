use std::collections::BTreeSet;

use domain::structure::{
    CancellationScope, StructureGoal, StructureGoalFailure, StructureGoalResult, StructureRequest,
    TargetFailure, TargetSelector, TargetStatus,
};

use super::super::{
    frontier::CapabilityIndex, target_control::DemandPlan, ActivityDag, ExecutableRegistry,
    RuntimeError, RuntimeReport, RuntimeStart,
};
use super::report_identity::{ReportActivity, ReportIdentity};
use super::request_identity::RequestIdentity;
use super::{outputs, validate_analysis_profiles, AnalysisRegistrationRequirements};

pub(in crate::structure_runtime) struct ReportInputs<'a> {
    pub start: &'a RuntimeStart<'a>,
    pub dag: &'a ActivityDag,
    pub capabilities: &'a CapabilityIndex,
    pub plan: &'a DemandPlan,
    pub bindings: &'a super::super::target_control::TargetConsumers,
    pub report: &'a RuntimeReport,
    pub captures: &'a std::collections::BTreeMap<String, domain::structure::SourceCaptureRef>,
    pub identity: &'a RequestIdentity<'a>,
    pub finalizing: bool,
}

pub(super) struct GoalContext<'a> {
    pub start: &'a RuntimeStart<'a>,
    pub finalizing: bool,
    pub profiles: AnalysisRegistrationRequirements,
    pub request: &'a StructureRequest,
    pub registry: &'a ExecutableRegistry,
    pub dag: &'a ActivityDag,
    pub capabilities: &'a CapabilityIndex,
    pub plan: &'a DemandPlan,
    pub bindings: &'a super::super::target_control::TargetConsumers,
    pub report: &'a RuntimeReport,
    pub request_consumer_id: String,
    pub captures: &'a std::collections::BTreeMap<String, domain::structure::SourceCaptureRef>,
    pub identity: ReportIdentity<'a>,
}

pub(in crate::structure_runtime) fn collect(
    inputs: ReportInputs<'_>,
) -> Result<Vec<StructureGoalResult>, RuntimeError> {
    let ReportInputs {
        start,
        dag,
        capabilities,
        plan,
        bindings,
        report,
        captures,
        identity,
        finalizing,
    } = inputs;
    let request = start.request;
    let profiles = validate_analysis_profiles(&request.goals, &request.analysis_profiles)?;
    let consumers = consumers(request, plan, captures);
    let context = GoalContext {
        start,
        finalizing,
        profiles,
        request,
        registry: start.registry,
        dag,
        capabilities,
        plan,
        bindings,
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
        identity: ReportIdentity::new(identity, dag, plan, report, &consumers)?,
    };
    let mut results = Vec::new();
    let mut bytes = 0u64;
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
    let mut results = super::super::window_archive::GoalResults::from(results);
    for archived in &report.goal_results {
        if archived.goal != StructureGoal::Analyze
            || plan.cancelled_targets.contains(&archived.consumer_id)
        {
            results.merge(archived.clone());
        }
    }
    Ok(results.into_vec())
}

fn append(
    results: &mut Vec<StructureGoalResult>,
    bytes: &mut u64,
    request: &StructureRequest,
    result: StructureGoalResult,
) -> Result<(), RuntimeError> {
    let length = serde_json::to_vec(&result)?.len() as u64;
    *bytes = bytes.checked_add(length).ok_or(RuntimeError::Capacity)?;
    if *bytes > request.resource_policy.bytes {
        return Err(RuntimeError::Capacity);
    }
    results.push(result);
    Ok(())
}

fn consumers(
    request: &StructureRequest,
    plan: &DemandPlan,
    captures: &std::collections::BTreeMap<String, domain::structure::SourceCaptureRef>,
) -> BTreeSet<String> {
    if !request.targets.is_empty() {
        return plan
            .active_targets
            .union(&plan.cancelled_targets)
            .cloned()
            .collect();
    }
    let mut sources = BTreeSet::new();
    for id in captures.keys() {
        if plan.active_targets.contains(id) || plan.cancelled_targets.contains(id) {
            sources.insert(id.clone());
        }
    }
    if sources.is_empty() {
        sources.extend(plan.active_targets.iter().cloned());
        sources.extend(plan.cancelled_targets.iter().cloned());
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
    for reported in context.identity.activities(consumer) {
        let activity = reported.record;
        if !supports(context, reported, goal)? {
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
            || context.identity.incomplete(&activity.target_id)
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

fn supports(
    context: &GoalContext<'_>,
    activity: &ReportActivity<'_>,
    goal: StructureGoal,
) -> Result<bool, RuntimeError> {
    let definition = activity.definition;
    let key = &activity.record.work_key;
    let identity = context.identity.subject(key)?;
    let target = definition.subject.target();
    Ok(match goal {
        StructureGoal::Inventory => {
            context
                .report
                .native_results
                .get(key)
                .is_some_and(|native| {
                    native.source_complete().is_some()
                        || matches!(native, super::super::NativeActivityResult::Observation(_))
                })
                || (definition.stage == domain::structure::StructureStage::ReadVerification
                    && context.identity.result(identity).is_some())
                || context
                    .report
                    .analysis_results
                    .get(key)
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
                context.report.native_results.get(key),
                Some(super::super::NativeActivityResult::Namespace(_))
            )
        }
        StructureGoal::RangeRead | StructureGoal::DeepVerify => {
            matches!(target, Some(TargetSelector::Block { .. }))
                && definition.work.operation_id == "complete-block-target"
                || matches!(context.report.native_results.get(key), Some(super::super::NativeActivityResult::Namespace(result)) if result.verify_content)
        }
        _ => false,
    })
}

fn missing_goal(context: &GoalContext<'_>, result: &mut StructureGoalResult) {
    if let Some(target) = context.identity.result(&result.consumer_id) {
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
