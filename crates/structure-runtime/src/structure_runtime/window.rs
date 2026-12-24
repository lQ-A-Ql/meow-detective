use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{ActivityState, CapabilityKind};
use source_kernel::source_runtime::SourcePublicationGuard;

use super::{coordinator::Coordinator, RuntimeError};

#[derive(Default)]
pub(super) struct RuntimeWindow {
    pub seeds: BTreeSet<String>,
    pub seed_views: BTreeSet<String>,
    pub anchor: Option<String>,
    pub awaiting_inventory: BTreeSet<(String, String, String)>,
    pub settling_inventory: bool,
    pub completed_dependencies: BTreeMap<String, ActivityState>,
    pub unavailable_dependencies: BTreeSet<String>,
    pub binding: Option<(
        String,
        String,
        String,
        persistence_sqlite::repositories::RunBindingProgress,
    )>,
    pub guards: BTreeMap<(usize, Option<usize>), SourcePublicationGuard>,
    pub peak_activities: usize,
    pub peak_capabilities: usize,
    pub peak_proofs: usize,
}

impl RuntimeWindow {
    pub(super) fn finish_report(
        self,
        report: &mut super::RuntimeReport,
        receipts: &source_kernel::source_runtime::VerificationBatchStats,
    ) {
        report.publication_guards.extend(self.guards);
        report.resident_window = super::RuntimeWindowStats {
            peak_activities: self.peak_activities,
            peak_capabilities: self.peak_capabilities,
            peak_proofs: self.peak_proofs,
            peak_receipts: receipts.peak_retained_receipts,
            retained_receipts: receipts.retained_receipts,
            retained_publication_guards: report.publication_guards.len(),
        };
    }
}

impl Coordinator<'_> {
    pub(super) fn retire_completed_window(&mut self) -> Result<(), RuntimeError> {
        self.sample_window();
        if self.dag.node_count() < self.window_limit() / 2 {
            return Ok(());
        }
        let retired = self
            .dag
            .definitions()
            .filter(|(key, _)| {
                self.states
                    .get(*key)
                    .is_some_and(|state| state.is_terminal())
            })
            .take(self.start.request.resource_policy.page_rows as usize)
            .map(|(key, _)| key.clone())
            .collect::<BTreeSet<_>>();
        if retired.is_empty() {
            return Ok(());
        }
        let mut targets = retired
            .iter()
            .map(|key| {
                self.dag
                    .get(key)
                    .ok_or(RuntimeError::InvalidDefinition)?
                    .subject
                    .identity()
                    .map_err(|_| RuntimeError::InvalidDefinition)
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        for key in &retired {
            targets.extend(
                self.target_control
                    .plan
                    .work_consumers
                    .get(key)
                    .into_iter()
                    .flatten()
                    .cloned(),
            );
        }
        self.archive_window_goals(&retired, &targets)?;
        for key in &retired {
            self.release_activity(key);
        }
        self.target_control.consumers.retire(&retired);
        self.target_control
            .plan
            .work_consumers
            .retain(|key, _| !retired.contains(key));
        self.target_control.demand_changed = true;
        self.dag.retire_completed(&retired)?;
        let required = self
            .dag
            .definitions()
            .flat_map(|(_, definition)| definition.dependencies.iter().cloned())
            .collect::<BTreeSet<_>>();
        self.target_control
            .window
            .completed_dependencies
            .retain(|key, _| required.contains(key));
        self.target_control
            .window
            .unavailable_dependencies
            .retain(|key| required.contains(key));
        self.release_capabilities();
        self.batch
            .release_unused()
            .map_err(super::proof_state::classify)?;
        Ok(())
    }

    fn release_activity(&mut self, key: &str) {
        if let Some(proof) = self
            .proofs
            .get(key)
            .filter(|_| !self.target_control.unavailable.contains_key(key))
        {
            let guard = proof.publication_guard();
            self.target_control
                .window
                .guards
                .insert(guard.window_identity(), guard);
        }
        self.target_control
            .window
            .completed_dependencies
            .insert(key.into(), self.states[key]);
        if self.target_control.unavailable.contains_key(key) {
            self.target_control
                .window
                .unavailable_dependencies
                .insert(key.into());
        }
        self.proofs.remove(key);
        self.states.remove(key);
        self.analysis_results.remove(key);
        self.native_results.remove(key);
        self.read_plans.remove(key);
        self.target_control.unavailable.remove(key);
    }

    fn release_capabilities(&mut self) {
        let mut retained = self.target_control.window.seeds.clone();
        retained.extend(self.target_control.window.anchor.iter().cloned());
        retained.extend(
            self.target_control
                .window
                .awaiting_inventory
                .iter()
                .map(|(_, _, anchor)| anchor.clone()),
        );
        retained.extend(
            self.waiting
                .values()
                .map(|(_, _, anchor, _)| anchor.clone()),
        );
        if self.start.request.targets.is_empty() {
            retained.extend(self.target_control.binding_failures.keys().cloned());
        }
        for (_, definition) in self.dag.definitions() {
            retained.extend(definition.work.input_capability_versions.iter().cloned());
        }
        let retired = self
            .capabilities
            .entries()
            .filter(|entry| {
                !retained.contains(&entry.capability.id)
                    && !self.frontier.is_queued(&entry.capability.id)
                    && !(entry.capability.kind == CapabilityKind::MemberMetadata
                        && (self
                            .target_control
                            .window
                            .seed_views
                            .contains(&entry.capability.view_id)
                            // Ceph binds cumulatively as authorized OSDs finish.
                            // A retired producer must remain available to that
                            // binding and supply its verified input proof.
                            || entry
                                .native_roles
                                .contains(super::native_ceph::NATIVE_CEPH_SOURCE_ROLE)))
            })
            .map(|entry| entry.capability.id.clone())
            .collect::<Vec<_>>();
        for id in retired {
            self.capabilities.remove(&id);
            self.proofs.remove(&id);
            self.target_control.binding_failures.remove(&id);
        }
    }

    fn collect_window_report(
        &self,
        keys: &BTreeSet<String>,
        targets: &BTreeSet<String>,
    ) -> Result<super::RuntimeReport, RuntimeError> {
        let states = self
            .states
            .iter()
            .filter(|(key, _)| keys.contains(*key))
            .map(|(key, state)| (key.clone(), *state))
            .collect();
        let mut report = super::report::collect(super::report::ReportContext {
            start: &self.start,
            activity_run_id: &self.activity_run_id,
            dag: &self.dag,
            states: &states,
            proofs: &self.proofs,
            results: self
                .results
                .iter()
                .filter(|(id, _)| targets.contains(*id))
                .map(|(id, result)| (id.clone(), result.clone()))
                .collect(),
            analysis_results: self
                .analysis_results
                .iter()
                .filter(|(key, _)| keys.contains(*key))
                .map(|(key, result)| (key.clone(), result.clone()))
                .collect(),
            native_results: self
                .native_results
                .iter()
                .filter(|(key, _)| keys.contains(*key))
                .map(|(key, result)| (key.clone(), result.clone()))
                .collect(),
            read_plans: self
                .read_plans
                .iter()
                .filter(|(key, _)| keys.contains(*key))
                .map(|(key, result)| (key.clone(), result.clone()))
                .collect(),
            pending_bindings: self.pending.len(),
        })?;
        super::report_availability::apply_recorded(
            &self.dag,
            self.target_control
                .unavailable
                .iter()
                .filter(|(key, _)| keys.contains(*key)),
            &mut report,
        )?;
        Ok(report)
    }

    fn archive_window_goals(
        &mut self,
        keys: &BTreeSet<String>,
        targets: &BTreeSet<String>,
    ) -> Result<(), RuntimeError> {
        let plan = super::target_control::DemandPlan {
            active_targets: targets
                .iter()
                .filter(|target| self.target_control.plan.active_targets.contains(*target))
                .cloned()
                .collect(),
            cancelled_targets: targets
                .iter()
                .filter(|target| self.target_control.plan.cancelled_targets.contains(*target))
                .cloned()
                .collect(),
            work_consumers: self.target_control.plan.work_consumers.clone(),
        };
        let report = self.collect_window_report(keys, targets)?;
        let goals = super::goal_requirements::collect(super::goal_requirements::ReportInputs {
            start: &self.start,
            dag: &self.dag,
            capabilities: &self.capabilities,
            plan: &plan,
            bindings: &self.target_control.consumers,
            report: &report,
            captures: &self.authorized_captures,
            identity: &self.report_identity,
            finalizing: false,
        })?;
        let key = report
            .activities
            .iter()
            .find(|activity| activity.state.is_terminal() && targets.contains(&activity.target_id))
            .ok_or(RuntimeError::InvalidOutput)?
            .work_key
            .clone();
        let archived = super::window_archive::WindowOutput {
            goals: goals
                .into_iter()
                .filter(|result| {
                    !result.work_keys.is_empty() && targets.contains(&result.consumer_id)
                })
                .collect(),
            targets: report.target_results,
            unavailable: report
                .unavailable_activities
                .into_iter()
                .filter(|(key, _)| {
                    report.activities.iter().any(|activity| {
                        &activity.work_key == key && targets.contains(&activity.target_id)
                    })
                })
                .collect(),
        };
        // A consumer may archive another resident activity's target result.
        // Keep that result until its actual subject owner has also retired.
        let resident_subjects = self
            .dag
            .definitions()
            .filter(|(key, _)| !keys.contains(*key))
            .map(|(_, definition)| {
                definition
                    .subject
                    .identity()
                    .map_err(|_| RuntimeError::InvalidDefinition)
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        super::window_archive::persist(
            &mut self.start,
            &key,
            &archived,
            report.publication_guards.into_values().collect(),
        )?;
        self.target_control.unavailable.extend(archived.unavailable);
        self.results
            .retain(|id, _| !targets.contains(id) || resident_subjects.contains(id));
        Ok(())
    }

    pub(super) fn window_limit(&self) -> usize {
        self.start.request.resource_policy.active_work_items as usize
    }

    pub(super) fn sample_window(&mut self) {
        let window = &mut self.target_control.window;
        window.peak_activities = window.peak_activities.max(self.dag.node_count());
        window.peak_capabilities = window.peak_capabilities.max(self.capabilities.len());
        window.peak_proofs = window.peak_proofs.max(self.proofs.len());
    }
}
