use std::{
    collections::BTreeMap,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    ActivityState, CancellationScope, RunOwner, SourceCaptureRef, StructureAttemptRef,
    StructureRequest, StructureSubmission, TargetFailure, TargetResult,
};
use persistence_sqlite::repositories::ActivityRecord;
use persistence_sqlite::repositories::RunActivityUpdate;
use persistence_sqlite::repositories::StructureRunRepo;

use persistence_sqlite::CaseWriteSession;
use source_kernel::source_runtime::VerificationBatch;

use super::{
    frontier::{CapabilityEntry, CapabilityIndex, Frontier, PendingBindings},
    source_scope_id, ActivityDag, ActivityDefinition, ActivityProof, ExecutableRegistry,
    RuntimeError,
};

pub struct RuntimeReport {
    pub run_id: String,
    pub activities: Vec<ActivityRecord>,
    pub unavailable_activities: BTreeMap<String, TargetFailure>,
    pub publication_guards:
        BTreeMap<(usize, Option<usize>), source_kernel::source_runtime::SourcePublicationGuard>,
    pub activity_stages: BTreeMap<String, domain::structure::StructureStage>,
    pub target_results: Vec<TargetResult>,
    pub goal_results: Vec<domain::structure::StructureGoalResult>,
    pub analysis_results: BTreeMap<String, super::LayerAnalysisResult>,
    pub native_results: BTreeMap<String, super::NativeActivityResult>,
    pub read_plans: BTreeMap<String, domain::structure::ReadOperationPlan>,
    pub pending_bindings: usize,
    pub activity_count: u64,
    pub failed_activity_count: u64,
    pub resident_window: RuntimeWindowStats,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RuntimeWindowStats {
    pub peak_activities: usize,
    pub peak_capabilities: usize,
    pub peak_proofs: usize,
    pub peak_receipts: u64,
    pub retained_receipts: usize,
    pub retained_publication_guards: usize,
}

pub struct RuntimeStart<'a> {
    pub connection: &'a mut CaseWriteSession,
    pub case_root: &'a Path,
    pub request: &'a StructureRequest,
    pub submission: &'a StructureSubmission,
    pub registry: &'a ExecutableRegistry,
    pub owner: &'a RunOwner,
    pub cancel: &'a Arc<AtomicBool>,
}

pub fn run(
    start: RuntimeStart<'_>,
    seeds: Vec<CapabilityEntry>,
    initial: Vec<ActivityDefinition>,
) -> Result<RuntimeReport, RuntimeError> {
    run_with_projection_lease(
        start,
        seeds,
        initial,
        persistence_sqlite::repositories::ProjectionSession::DEFAULT_LEASE_MS,
    )
}

pub fn run_with_projection_lease(
    start: RuntimeStart<'_>,
    seeds: Vec<CapabilityEntry>,
    initial: Vec<ActivityDefinition>,
    lease_duration_ms: std::num::NonZeroU32,
) -> Result<RuntimeReport, RuntimeError> {
    start
        .request
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    super::goal_requirements::validate_analysis_profiles(
        &start.request.goals,
        &start.request.analysis_profiles,
    )?;
    let resources = Arc::new(super::run_resources::RunResources::new(
        &start.request.resource_policy,
    )?);
    run_validated(start, seeds, initial, resources, lease_duration_ms)
}

pub fn run_with_pool(
    start: RuntimeStart<'_>,
    seeds: Vec<CapabilityEntry>,
    initial: Vec<ActivityDefinition>,
    root_pool: &source_kernel::resources::ResourcePool,
) -> Result<RuntimeReport, RuntimeError> {
    start
        .request
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    super::goal_requirements::validate_analysis_profiles(
        &start.request.goals,
        &start.request.analysis_profiles,
    )?;
    let resources = Arc::new(super::run_resources::RunResources::with_pool(
        root_pool,
        &start.request.resource_policy,
    )?);
    run_validated(
        start,
        seeds,
        initial,
        resources,
        persistence_sqlite::repositories::ProjectionSession::DEFAULT_LEASE_MS,
    )
}

pub(crate) fn run_validated(
    start: RuntimeStart<'_>,
    seeds: Vec<CapabilityEntry>,
    initial: Vec<ActivityDefinition>,
    resources: Arc<super::run_resources::RunResources>,
    lease_duration_ms: std::num::NonZeroU32,
) -> Result<RuntimeReport, RuntimeError> {
    if start.connection.in_transaction() {
        return Err(RuntimeError::InvalidDefinition);
    }
    super::persistence::require_running_owner(&start)?;
    let activity_run_id = start
        .owner
        .activity_run_id()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let _resource_scope = resources.enter();
    let recovery = super::lineage_recovery::LineageRecovery::new(&start)?;
    let scope_id = source_scope_id(start.request)?;
    if seeds.iter().any(|entry| entry.scope_id != scope_id) {
        return Err(RuntimeError::InvalidDefinition);
    }
    let limit = start.request.resource_policy.active_work_items as usize;
    let capability_limit = seeds.len() * 2 + limit * 2;
    let batch = verification_batch(&start)?;
    let target_control = super::target_control::RuntimeTargetControl::new(
        &*start.connection,
        start.owner,
        start.request,
        start.submission,
    )?;
    let report_identity = super::goal_requirements::RequestIdentity::new(start.request)?;
    let projection_memory = resources
        .projection_memory(start.cancel)
        .map_err(|error| super::proof_state::classify(error.into_io()))?;
    let mut projection = persistence_sqlite::repositories::ProjectionSession::new(
        &*start.connection,
        &start.owner.key.case_id,
        limit,
        start.request.resource_policy.page_bytes as usize,
    )
    .map_err(evidence_lineage::LineagePublicationError::from)?;
    projection.lease_duration_ms = lease_duration_ms;
    let mut runtime = Coordinator {
        authorized_captures: start
            .request
            .source_scope
            .iter()
            .map(|capture| {
                Ok((
                    domain::structure::canonical_identity("source-capture-v1", capture)?,
                    capture.clone(),
                ))
            })
            .collect::<Result<_, RuntimeError>>()?,
        start,
        scope_id,
        activity_run_id,
        batch: Arc::new(batch),
        dag: ActivityDag::new(limit, limit * 4)?,
        capabilities: CapabilityIndex::with_limits(capability_limit, capability_limit * 8)?,
        frontier: Frontier::new(capability_limit)?,
        pending: PendingBindings::with_limits(limit, limit * 8)?,
        waiting: BTreeMap::new(),
        proofs: BTreeMap::new(),
        states: BTreeMap::new(),
        publishing: Default::default(),
        results: BTreeMap::new(),
        readiness: super::readiness::Readiness::default(),
        analysis_results: BTreeMap::new(),
        native_results: BTreeMap::new(),
        read_plans: BTreeMap::new(),
        target_control,
        report_identity,
        resources,
        recovery,
        projection,
        _projection_memory: projection_memory,
    };
    runtime.target_control.window.seeds = seeds
        .iter()
        .map(|entry| entry.capability.id.clone())
        .collect();
    runtime.target_control.window.seed_views = seeds
        .iter()
        .map(|entry| entry.capability.view_id.clone())
        .collect();
    runtime
        .capabilities
        .prepare_batch(&seeds, &mut runtime.frontier)?
        .publish();
    crate::postprocess_timing::measure("restoreActivities", || runtime.restore_persisted())?;
    runtime.insert(initial)?;
    runtime.drive()?;
    crate::postprocess_timing::measure("collectRunReport", || runtime.report())
}

fn verification_batch(start: &RuntimeStart<'_>) -> Result<VerificationBatch, RuntimeError> {
    let attempt = Some(StructureAttemptRef {
        attempt_id: start.owner.attempt_id.clone(),
        owner: start.owner.owner_id.clone(),
    });
    let batch = if start
        .request
        .goals
        .contains(&domain::structure::StructureGoal::DeepVerify)
    {
        VerificationBatch::new_deep(attempt)?
    } else {
        VerificationBatch::new(attempt)?
    };
    let trace = super::native_read_trace::NativeTraceFactory::new(
        start.case_root,
        &start.request.resource_policy,
    )
    .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?;
    batch
        .with_native_trace(Arc::new(trace))
        .map_err(RuntimeError::Io)
}

pub(super) struct Coordinator<'a> {
    pub(super) start: RuntimeStart<'a>,
    pub(super) scope_id: String,
    pub(super) activity_run_id: String,
    pub(super) batch: Arc<VerificationBatch>,
    pub(super) dag: ActivityDag,
    pub(super) capabilities: CapabilityIndex,
    pub(super) frontier: Frontier,
    pub(super) pending: PendingBindings,
    pub(super) waiting: BTreeMap<String, (String, String, String, String)>,
    pub(super) proofs: BTreeMap<String, Arc<ActivityProof>>,
    pub(super) states: BTreeMap<String, ActivityState>,
    pub(super) publishing: std::collections::BTreeSet<String>,
    pub(super) results: BTreeMap<String, TargetResult>,
    pub(super) readiness: super::readiness::Readiness,
    pub(super) analysis_results: BTreeMap<String, super::LayerAnalysisResult>,
    pub(super) native_results: BTreeMap<String, super::NativeActivityResult>,
    pub(super) authorized_captures: BTreeMap<String, SourceCaptureRef>,
    pub(super) read_plans: BTreeMap<String, domain::structure::ReadOperationPlan>,
    pub(super) target_control: super::target_control::RuntimeTargetControl,
    pub(super) report_identity: super::goal_requirements::RequestIdentity<'a>,
    pub(super) resources: Arc<super::run_resources::RunResources>,
    pub(super) recovery: super::lineage_recovery::LineageRecovery,
    pub(super) projection: persistence_sqlite::repositories::ProjectionSession,
    _projection_memory: Option<source_kernel::resources::ResourcePermit>,
}

#[cfg(test)]
#[path = "../../tests/unit/structure_runtime_discovery.rs"]
mod tests;

impl Coordinator<'_> {
    pub(super) fn insert(
        &mut self,
        definitions: Vec<ActivityDefinition>,
    ) -> Result<(), RuntimeError> {
        let completed = self.completed_dependencies(&definitions)?;
        for definition in &definitions {
            let handler = self
                .start
                .registry
                .get(&definition.work.adapter_id, &definition.work.operation_id)
                .ok_or(RuntimeError::MissingOperation)?;
            let descriptor = handler.descriptor();
            if descriptor.adapter_version != definition.work.adapter_version
                || descriptor.stage != definition.stage
                || definition.scope_id != self.scope_id
            {
                return Err(RuntimeError::InvalidDefinition);
            }
            for id in &definition.work.input_capability_versions {
                if self.capabilities.get(id)?.is_none() {
                    self.restore_input(id)?;
                }
                let entry = self
                    .capabilities
                    .get(id)?
                    .ok_or(RuntimeError::InvalidDefinition)?;
                if entry.scope_id != definition.scope_id {
                    return Err(RuntimeError::InvalidDefinition);
                }
            }
            for capture in definition.subject.captures() {
                let id = domain::structure::canonical_identity("source-capture-v1", capture)?;
                if self.authorized_captures.get(&id) != Some(capture) {
                    return Err(RuntimeError::InvalidDefinition);
                }
            }
        }
        let inserted = self.dag.insert_with_completed(definitions, &completed)?;
        self.index_control_bindings(&inserted)?;
        self.refresh_target_control()?;
        self.register_demanded()
    }

    pub(super) fn cancel_active(&mut self) -> Result<(), RuntimeError> {
        let active = self
            .states
            .iter()
            .filter(|(key, state)| !state.is_terminal() && !self.publishing.contains(*key))
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in active {
            self.fail(
                &key,
                ActivityState::Cancelled,
                TargetFailure::Cancelled {
                    scope: CancellationScope::Run,
                },
            )?;
        }
        Ok(())
    }

    pub(super) fn fail(
        &mut self,
        key: &str,
        state: ActivityState,
        failure: TargetFailure,
    ) -> Result<(), RuntimeError> {
        let result = self
            .dag
            .get(key)
            .expect("failed activity is absent")
            .failure_result(failure.clone())?;
        self.transition(key, state, None, Some(&failure))?;
        if let Some(result) = result {
            if failure != TargetFailure::RequiredDependencyFailed
                || !self.results.contains_key(&result.target_id)
            {
                self.results.insert(result.target_id.clone(), result);
            }
        } else {
            for target in &self.start.request.targets {
                let id = target
                    .identity()
                    .map_err(|_| RuntimeError::InvalidDefinition)?;
                if self
                    .dag
                    .definitions()
                    .any(|(_, definition)| definition.subject.target() == Some(target))
                {
                    continue;
                }
                if self
                    .target_control
                    .plan
                    .work_consumers
                    .get(key)
                    .is_some_and(|consumers| consumers.contains(&id))
                    && self.results.get(&id).is_none_or(|result| {
                        matches!(
                            result.error,
                            Some(TargetFailure::MissingCapabilities { .. })
                                | Some(TargetFailure::MissingEvidence { .. })
                        )
                    })
                {
                    let result =
                        super::target_control::failure::target_result(target, failure.clone())?;
                    self.results.insert(id, result);
                }
            }
        }
        Ok(())
    }

    pub(super) fn transition(
        &mut self,
        key: &str,
        next: ActivityState,
        receipt: Option<&str>,
        failure: Option<&TargetFailure>,
    ) -> Result<(), RuntimeError> {
        let expected = *self
            .states
            .get(key)
            .ok_or(RuntimeError::InvalidDefinition)?;
        StructureRunRepo::new(&*self.start.connection).transition_activity(
            self.start.owner,
            RunActivityUpdate {
                work_key: key,
                expected,
                next,
                receipt,
                failure,
            },
        )?;
        self.states.insert(key.into(), next);
        if next.is_terminal() {
            self.target_control.completed(key);
            self.readiness.completed(key, next);
        }
        Ok(())
    }

    fn report(mut self) -> Result<RuntimeReport, RuntimeError> {
        let binding_failures = self.binding_goal_results()?;
        self.refresh_target_control()?;
        let control = super::target_control::PersistedTargetControl::load(
            &*self.start.connection,
            self.start.owner,
        )?;
        let plan = self
            .target_control
            .demand(&control, self.start.request, &self.dag)?;
        let cancelled = plan.cancelled_results(self.start.request, &self.dag)?;
        for result in super::target_control::bootstrap_failed_targets(
            &*self.start.connection,
            self.start.owner,
            &self.target_control.submission,
        )? {
            self.results
                .entry(result.target_id.clone())
                .or_insert(result);
        }
        let mut report = super::report::collect(super::report::ReportContext {
            start: &self.start,
            activity_run_id: &self.activity_run_id,
            dag: &self.dag,
            states: &self.states,
            proofs: &self.proofs,
            results: self.results,
            analysis_results: self.analysis_results,
            native_results: self.native_results,
            read_plans: self.read_plans,
            pending_bindings: self.pending.len(),
        })?;
        report
            .activity_stages
            .retain(|key, _| self.states.contains_key(key));
        super::window_archive::restore(&self.start, &self.capabilities, &mut report)?;
        super::report_availability::apply_recorded(
            &self.dag,
            &self.target_control.unavailable,
            &mut report,
        )?;
        super::report_availability::refresh_archived(&self.start, &mut report)?;
        plan.retain_target_results(&mut report.target_results);
        report.target_results.extend(cancelled);
        report.goal_results =
            super::goal_requirements::collect(super::goal_requirements::ReportInputs {
                start: &self.start,
                dag: &self.dag,
                capabilities: &self.capabilities,
                plan: &plan,
                bindings: &self.target_control.consumers,
                report: &report,
                captures: &self.authorized_captures,
                identity: &self.report_identity,
                finalizing: true,
            })?;
        for failure in binding_failures {
            report.goal_results.retain(|result| {
                !(result.consumer_id == failure.consumer_id
                    && result.goal == failure.goal
                    && result.profile_id == failure.profile_id)
            });
            report.goal_results.push(failure);
        }
        super::window_availability::refresh(
            &mut self.start,
            &mut self.target_control.window.guards,
            &mut report,
        )?;
        self.target_control
            .window
            .finish_report(&mut report, &self.batch.stats().map_err(RuntimeError::Io)?);
        (report.activity_count, report.failed_activity_count) =
            StructureRunRepo::new(&*self.start.connection).activity_counts(self.start.owner)?;
        Ok(report)
    }
}
