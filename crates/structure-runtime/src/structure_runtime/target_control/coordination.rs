use std::{collections::BTreeSet, sync::atomic::Ordering};

use domain::structure::{ActivityState, CancellationScope, TargetFailure};

use super::super::{
    coordinator::Coordinator, frontier::CapabilityEntry, BindingContext, RuntimeError,
};
use super::PersistedTargetControl;

impl Coordinator<'_> {
    pub(in crate::structure_runtime) fn record_derived_consumers(
        &mut self,
        native: &super::super::NativeActivityResult,
    ) -> Result<(), RuntimeError> {
        use super::super::NativeActivityResult;
        let parents = match native {
            NativeActivityResult::Derived(result) => result.plan.parents.as_slice(),
            NativeActivityResult::Ceph(result) if result.is_derived() => result.inputs(),
            _ => return Ok(()),
        };
        for parent in parents {
            self.target_control
                .consumers
                .bind_derived(&parent.capture, native.source_capture())?;
        }
        self.target_control.demand_changed = true;
        Ok(())
    }

    pub(in crate::structure_runtime) fn index_control_bindings(
        &mut self,
        keys: &BTreeSet<String>,
    ) -> Result<(), RuntimeError> {
        self.target_control.demand_changed |= !keys.is_empty();
        self.target_control.consumers.bind_definitions(
            self.start.request,
            &self.dag,
            keys,
            &self.capabilities,
            &self.authorized_captures,
            &self.target_control.resolved.input_source_ids,
        )?;
        for (input, source) in &self.target_control.input_aliases {
            if self.target_control.consumers.targets().contains(source)
                && !self.target_control.consumers.explicit
            {
                self.target_control.consumers.bind_input(input, source)?;
            }
        }
        Ok(())
    }

    pub(in crate::structure_runtime) fn refresh_target_control(
        &mut self,
    ) -> Result<(), RuntimeError> {
        let control = crate::postprocess_timing::measure("readTargetControl", || {
            PersistedTargetControl::load(&*self.start.connection, self.start.owner)
        })?;
        if !self.target_control.demand_changed
            && self.target_control.last_control.as_ref() == Some(&control)
            && !self.start.cancel.load(Ordering::Acquire)
        {
            return Ok(());
        }
        if self.target_control.consumers.explicit
            && self.target_control.last_control.as_ref() == Some(&control)
        {
            self.target_control.plan.refresh_relations(
                self.start.request,
                &self.dag,
                &self.target_control.consumers,
            )?;
        } else {
            self.target_control.plan =
                self.target_control
                    .demand(&control, self.start.request, &self.dag)?;
        }
        self.target_control.last_control = Some(control.clone());
        self.target_control.demand_changed = false;
        if control.is_run_cancelled() || self.start.cancel.load(Ordering::Acquire) {
            self.start.cancel.store(true, Ordering::Release);
            self.target_control.cancel_run();
            return Ok(());
        }
        self.target_control
            .activities
            .synchronize(&self.target_control.plan)?;
        let abandoned = self
            .states
            .iter()
            .filter(|(key, state)| {
                !state.is_terminal()
                    && **state != ActivityState::Running
                    && !self.target_control.plan.needs(key)
            })
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in abandoned {
            self.fail(
                &key,
                ActivityState::Cancelled,
                TargetFailure::Cancelled {
                    scope: CancellationScope::Target,
                },
            )?;
        }
        Ok(())
    }

    pub(in crate::structure_runtime) fn register_demanded(&mut self) -> Result<(), RuntimeError> {
        let keys = self
            .target_control
            .plan
            .work_consumers
            .keys()
            .filter(|key| !self.states.contains_key(*key))
            .cloned()
            .collect::<BTreeSet<_>>();
        let states = super::super::persistence::register(
            &mut self.start,
            &self.activity_run_id,
            &self.dag,
            &keys,
            self.target_control.window.binding.as_ref(),
        )?;
        self.states.extend(states);
        let mut schedulable = keys;
        self.defer_unpublished_outputs(&mut schedulable)?;
        self.readiness.register_with_completed(
            &schedulable,
            &self.dag,
            &self.states,
            &self.target_control.window.completed_dependencies,
        )?;
        if self.start.cancel.load(Ordering::Acquire) {
            return Ok(());
        }
        self.restore_outputs(&schedulable)?;
        self.block_unavailable_inputs(&schedulable)?;
        Ok(())
    }

    pub(in crate::structure_runtime) fn record_control_capabilities(
        &mut self,
        key: &str,
        capabilities: &[CapabilityEntry],
    ) -> Result<(), RuntimeError> {
        self.target_control.demand_changed |= !capabilities.is_empty();
        self.target_control
            .consumers
            .record_capabilities(&self.dag, key, capabilities)?;
        Ok(())
    }

    pub(in crate::structure_runtime) fn record_published_capabilities(
        &mut self,
        key: &str,
        capabilities: &[CapabilityEntry],
    ) -> Result<(), RuntimeError> {
        self.target_control.demand_changed |= !capabilities.is_empty();
        self.target_control
            .consumers
            .record_validated_capabilities(&self.dag, key, capabilities)?;
        Ok(())
    }

    pub(in crate::structure_runtime) fn block_unavailable_inputs(
        &mut self,
        keys: &BTreeSet<String>,
    ) -> Result<(), RuntimeError> {
        for key in keys {
            if self.states[key].is_terminal() {
                continue;
            }
            let definition = self.dag.get(key).ok_or(RuntimeError::InvalidDefinition)?;
            if !definition
                .dependencies
                .is_disjoint(&self.target_control.window.unavailable_dependencies)
            {
                self.fail(
                    key,
                    ActivityState::Blocked,
                    TargetFailure::RequiredDependencyFailed,
                )?;
                continue;
            }
            if definition
                .work
                .input_capability_versions
                .iter()
                .any(|id| self.target_control.binding_failures.contains_key(id))
            {
                self.fail(
                    key,
                    ActivityState::Blocked,
                    TargetFailure::RequiredDependencyFailed,
                )?;
                continue;
            }
            if let Some(failure) = self.target_control.unavailable_dependency(&self.dag, key)? {
                self.fail(key, ActivityState::Blocked, failure)?;
            }
        }
        Ok(())
    }

    pub(in crate::structure_runtime) fn accept_control_result(
        &mut self,
        target_id: &str,
        anchor: &str,
    ) -> Result<bool, RuntimeError> {
        self.target_control.consumers.admit_result(target_id)?;
        self.target_control.demand_changed = true;
        if self.start.request.targets.is_empty() {
            let entry = self
                .capabilities
                .get(anchor)?
                .ok_or(RuntimeError::InvalidDefinition)?;
            if let Some(capture) = (BindingContext {
                request: self.start.request,
                changed: entry,
                capabilities: &self.capabilities,
                admitted_captures: &self.authorized_captures,
                source_queries: None,
            })
            .source_capture_for_view(&entry.capability.view_id)?
            {
                let source = domain::structure::ActivitySubject::Source {
                    capture: capture.clone(),
                }
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?;
                self.target_control
                    .consumers
                    .aliases
                    .entry(source)
                    .or_default()
                    .insert(target_id.into());
            }
        }
        self.refresh_target_control()?;
        Ok(self.target_control.plan.active_targets.contains(target_id))
    }
}
