use std::{
    collections::BTreeMap,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    ActivityState, CancellationScope, RunOwner, SourceCaptureRef, StructureAttemptRef,
    StructureRequest, StructureSubmission, TargetFailure, TargetResult,
};
use persistence_sqlite::repositories::{
    structure_activity_repo::ActivityRecord,
    structure_run_repo::{RunActivityUpdate, StructureRunRepo},
};
use rusqlite::Connection;
use source_kernel::source_runtime::verification::VerificationBatch;

use super::{
    frontier::{CapabilityEntry, CapabilityIndex, Frontier, PendingBindings},
    source_scope_id, ActivityDag, ActivityDefinition, ActivityProof, BindingContext,
    BindingDecision, ExecutableRegistry, RuntimeError,
};

pub struct RuntimeReport {
    pub run_id: String,
    pub activities: Vec<ActivityRecord>,
    pub unavailable_activities: BTreeMap<String, TargetFailure>,
    pub revocation_witnesses:
        BTreeMap<String, Vec<source_kernel::source_runtime::lease::SourceReadLease>>,
    pub activity_stages: BTreeMap<String, domain::structure::StructureStage>,
    pub target_results: Vec<TargetResult>,
    pub goal_results: Vec<domain::structure::StructureGoalResult>,
    pub analysis_results: BTreeMap<String, super::LayerAnalysisResult>,
    pub native_results: BTreeMap<String, super::NativeActivityResult>,
    pub read_plans: BTreeMap<String, domain::structure::ReadOperationPlan>,
    pub pending_bindings: usize,
}

pub struct RuntimeStart<'a> {
    pub connection: &'a Connection,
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
    start
        .request
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    super::goal_requirements::validate_analysis_profiles(
        &start.request.goals,
        &start.request.analysis_profiles,
    )?;
    run_validated(start, seeds, initial)
}

pub(crate) fn run_validated(
    start: RuntimeStart<'_>,
    seeds: Vec<CapabilityEntry>,
    initial: Vec<ActivityDefinition>,
) -> Result<RuntimeReport, RuntimeError> {
    if !start.connection.is_autocommit() {
        return Err(RuntimeError::InvalidDefinition);
    }
    super::persistence::require_running_owner(&start)?;
    let activity_run_id = start
        .owner
        .activity_run_id()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let resources = Arc::new(super::run_resources::RunResources::new(
        &start.request.resource_policy,
    )?);
    let _resource_scope = resources.enter();
    if !start.cancel.load(std::sync::atomic::Ordering::Acquire) {
        super::lineage_completion::recover(&start)?;
    }
    let scope_id = source_scope_id(start.request)?;
    if seeds.iter().any(|entry| entry.scope_id != scope_id) {
        return Err(RuntimeError::InvalidDefinition);
    }
    let limit = start.request.resource_policy.active_work_items as usize;
    let batch = verification_batch(&start)?;
    let capability_roles = seeds
        .iter()
        .map(|entry| (&entry.capability.id, entry.native_roles.len()))
        .collect::<BTreeMap<_, _>>()
        .into_values()
        .sum();
    let target_control = super::target_control::RuntimeTargetControl::new(
        start.connection,
        start.owner,
        start.request,
        start.submission,
    )?;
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
        activity_run_id,
        batch: Arc::new(batch),
        dag: ActivityDag::new(limit, limit * 4)?,
        capabilities: CapabilityIndex::with_limits(limit, limit * 8)?,
        capability_roles,
        frontier: Frontier::new(limit)?,
        pending: PendingBindings::with_limits(limit, limit * 8)?,
        waiting: BTreeMap::new(),
        proofs: BTreeMap::new(),
        states: BTreeMap::new(),
        results: BTreeMap::new(),
        readiness: super::readiness::Readiness::default(),
        analysis_results: BTreeMap::new(),
        native_results: BTreeMap::new(),
        read_plans: BTreeMap::new(),
        target_control,
        resources,
    };
    runtime
        .capabilities
        .publish_batch_to_frontier(seeds, &mut runtime.frontier)?;
    runtime.insert(initial)?;
    runtime.drive()?;
    runtime.report()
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
    pub(super) activity_run_id: String,
    pub(super) batch: Arc<VerificationBatch>,
    pub(super) dag: ActivityDag,
    pub(super) capabilities: CapabilityIndex,
    pub(super) capability_roles: usize,
    pub(super) frontier: Frontier,
    pending: PendingBindings,
    waiting: BTreeMap<String, (String, String, String)>,
    pub(super) proofs: BTreeMap<String, Arc<ActivityProof>>,
    pub(super) states: BTreeMap<String, ActivityState>,
    pub(super) results: BTreeMap<String, TargetResult>,
    pub(super) readiness: super::readiness::Readiness,
    pub(super) analysis_results: BTreeMap<String, super::LayerAnalysisResult>,
    pub(super) native_results: BTreeMap<String, super::NativeActivityResult>,
    pub(super) authorized_captures: BTreeMap<String, SourceCaptureRef>,
    pub(super) read_plans: BTreeMap<String, domain::structure::ReadOperationPlan>,
    pub(super) target_control: super::target_control::RuntimeTargetControl,
    pub(super) resources: Arc<super::run_resources::RunResources>,
}

impl Coordinator<'_> {
    fn insert(&mut self, definitions: Vec<ActivityDefinition>) -> Result<(), RuntimeError> {
        for definition in &definitions {
            let handler = self
                .start
                .registry
                .get(&definition.work.adapter_id, &definition.work.operation_id)
                .ok_or(RuntimeError::MissingOperation)?;
            let descriptor = handler.descriptor();
            if descriptor.adapter_version != definition.work.adapter_version
                || descriptor.stage != definition.stage
                || definition.scope_id != source_scope_id(self.start.request)?
            {
                return Err(RuntimeError::InvalidDefinition);
            }
            if let Some(capture) = definition.subject.source() {
                let id = definition
                    .subject
                    .identity()
                    .map_err(|_| RuntimeError::InvalidDefinition)?;
                if self.authorized_captures.get(&id) != Some(capture) {
                    return Err(RuntimeError::InvalidDefinition);
                }
            }
            for id in &definition.work.input_capability_versions {
                let entry = self
                    .capabilities
                    .get(id)?
                    .ok_or(RuntimeError::InvalidDefinition)?;
                if entry.scope_id != definition.scope_id {
                    return Err(RuntimeError::InvalidDefinition);
                }
            }
        }
        let inserted = self.dag.insert_batch(definitions)?;
        self.index_control_bindings(&inserted)?;
        self.refresh_target_control()?;
        self.register_demanded()
    }

    pub(super) fn cancel_active(&mut self) -> Result<(), RuntimeError> {
        let active = self
            .states
            .iter()
            .filter(|(_, state)| !state.is_terminal())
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

    pub(super) fn discover(&mut self, id: &str) -> Result<(), RuntimeError> {
        let changed = self
            .capabilities
            .get(id)?
            .ok_or(RuntimeError::InvalidOutput)?
            .clone();
        let mut operations = self
            .start
            .registry
            .matching(&changed)
            .into_iter()
            .map(|handler| {
                let descriptor = handler.descriptor();
                (
                    descriptor.adapter_id,
                    descriptor.operation_id,
                    id.to_owned(),
                    None,
                )
            })
            .collect::<Vec<_>>();
        for candidate in self.pending.on_publish(&changed)? {
            let (adapter, operation, anchor) = self
                .waiting
                .get(&candidate)
                .ok_or(RuntimeError::InvalidDefinition)?
                .clone();
            operations.push((adapter, operation, anchor, Some(candidate)));
        }
        for (adapter, operation, anchor, pending_id) in operations {
            if !self.start.request.adapter_hints.is_empty()
                && !self.start.request.adapter_hints.contains(&adapter)
            {
                continue;
            }
            let handler = self
                .start
                .registry
                .get(&adapter, &operation)
                .ok_or(RuntimeError::MissingOperation)?;
            let anchor_entry = self
                .capabilities
                .get(&anchor)?
                .ok_or(RuntimeError::InvalidDefinition)?;
            let decision = handler.bind(&BindingContext {
                request: self.start.request,
                changed: anchor_entry,
                capabilities: &self.capabilities,
                admitted_captures: &self.authorized_captures,
            })?;
            self.apply_binding(decision, adapter, operation, anchor, pending_id)?;
        }
        Ok(())
    }

    fn apply_binding(
        &mut self,
        decision: BindingDecision,
        adapter: String,
        operation: String,
        anchor: String,
        pending_id: Option<String>,
    ) -> Result<(), RuntimeError> {
        if let Some(id) = &pending_id {
            self.pending.remove(id)?;
            self.waiting.remove(id);
        }
        match decision {
            BindingDecision::NotMatched => {}
            BindingDecision::Rejected(results) => {
                for result in results {
                    result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
                    if result.status == domain::structure::TargetStatus::Verified {
                        return Err(RuntimeError::InvalidOutput);
                    }
                    if !self.accept_control_result(&result.target_id, &anchor)? {
                        continue;
                    }
                    self.results.insert(result.target_id.clone(), result);
                }
            }
            BindingDecision::Bound(definitions) => self.insert(definitions)?,
            BindingDecision::RequiresEvidence {
                candidate_id,
                prerequisites,
                result,
            } => {
                let result = *result;
                result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
                if result.status != domain::structure::TargetStatus::NeedsEvidence {
                    return Err(RuntimeError::InvalidOutput);
                }
                if let Some(existing) = self.waiting.get(&candidate_id) {
                    if existing != &(adapter.clone(), operation.clone(), anchor.clone()) {
                        return Err(RuntimeError::ConflictingWork);
                    }
                }
                self.pending.register(candidate_id.clone(), prerequisites)?;
                if !self.accept_control_result(&result.target_id, &anchor)? {
                    self.pending.remove(&candidate_id)?;
                    return Ok(());
                }
                self.waiting
                    .insert(candidate_id, (adapter, operation, anchor));
                self.results.insert(result.target_id.clone(), result);
            }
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
            self.results.insert(result.target_id.clone(), result);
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
        StructureRunRepo::new(self.start.connection).transition_activity(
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
        self.refresh_target_control()?;
        let control = super::target_control::PersistedTargetControl::load(
            self.start.connection,
            self.start.owner,
        )?;
        let plan = self
            .target_control
            .demand(&control, self.start.request, &self.dag)?;
        let cancelled = plan.cancelled_results(self.start.request, &self.dag)?;
        for result in super::target_control::bootstrap_failed_targets(
            self.start.connection,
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
            capabilities: &self.capabilities,
            results: self.results,
            analysis_results: self.analysis_results,
            native_results: self.native_results,
            read_plans: self.read_plans,
            pending_bindings: self.pending.len(),
        })?;
        report
            .activity_stages
            .retain(|key, _| self.states.contains_key(key));
        for (key, failure) in &self.target_control.unavailable {
            if let Some(result) = self
                .dag
                .get(key)
                .ok_or(RuntimeError::InvalidDefinition)?
                .failure_result(failure.clone())?
            {
                report
                    .target_results
                    .retain(|prior| prior.target_id != result.target_id);
                report.target_results.push(result);
            }
            report
                .unavailable_activities
                .insert(key.clone(), failure.clone());
        }
        plan.retain_target_results(&mut report.target_results);
        report.target_results.extend(cancelled);
        report.goal_results = super::goal_requirements::collect(
            self.start.request,
            self.start.registry,
            &self.dag,
            &self.capabilities,
            &plan,
            &report,
            &self.target_control.submission,
        )?;
        Ok(report)
    }
}
