use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use domain::structure::{CapabilityKind, StructureStage};
use serde::{Deserialize, Serialize};

use super::super::{
    frontier::BindingPrerequisite, native_discovery::NativeInputBinding, ActivityDefinition,
    ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor, ExecutionContext,
    NativeActivityResult, RuntimeError, StructureOperation,
};
use super::{NativeCephResult, NativeCephState, SourceBinding};

pub(super) struct CephCollectionOperation {
    pub state: Arc<Mutex<NativeCephState>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Parameters {
    inputs: Vec<NativeInputBinding>,
}

impl StructureOperation for CephCollectionOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        super::binding::descriptor(
            "native-ceph-collection",
            "bind-authorized-ceph-evidence",
            super::NATIVE_CEPH_SOURCE_ROLE,
            StructureStage::IdentityBinding,
        )
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !super::binding::needed(context) {
            return Ok(BindingDecision::NotMatched);
        }
        let state = self.state.lock().map_err(|_| super::state_error())?;
        let mut groups = BTreeMap::<String, Vec<&SourceBinding>>::new();
        for entry in context.capabilities.matching(&BindingPrerequisite {
            scope_id: context.changed.scope_id.clone(),
            kind: CapabilityKind::MemberMetadata,
            native_role: super::NATIVE_CEPH_SOURCE_ROLE.into(),
        })? {
            let source = state
                .sources
                .get(&entry.capability.id)
                .ok_or(RuntimeError::InvalidDefinition)?;
            let key =
                domain::structure::canonical_identity("source-capture-v1", &source.input.capture)?;
            if source.scope_id != context.changed.scope_id
                || source.input.capture.source.case_id != context.request.case_id
                || context.admitted_captures.get(&key) != Some(&source.input.capture)
            {
                return Err(RuntimeError::InvalidDefinition);
            }
            if let Some(cluster) =
                super::planning::cluster_identity(std::slice::from_ref(&source.evidence))?
            {
                groups.entry(cluster).or_default().push(source);
            }
        }
        let mut definitions = Vec::new();
        for sources in groups.values_mut() {
            sources.sort_by(|left, right| {
                left.input
                    .capture
                    .source
                    .source_id
                    .cmp(&right.input.capture.source.source_id)
            });
            let parameters = Parameters {
                inputs: sources.iter().map(|source| source.input.clone()).collect(),
            };
            definitions.push(super::binding::definition(
                self.descriptor(),
                &context.changed.scope_id,
                &parameters.inputs,
                sources
                    .iter()
                    .map(|source| source.producer.clone())
                    .collect(),
                serde_json::to_value(&parameters)?,
            )?);
        }
        Ok(BindingDecision::Bound(definitions))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let parameters = Parameters::deserialize(&activity.parameters)
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        super::binding::validate_inputs(&parameters.inputs, activity, context)?;
        context.require_running_activity(&context.connection, activity)?;
        let cached = {
            let state = self.state.lock().map_err(|_| super::state_error())?;
            parameters
                .inputs
                .iter()
                .map(|input| {
                    state
                        .sources
                        .get(&input.capability.id)
                        .filter(|binding| binding.input == *input)
                        .map(|binding| binding.evidence.clone())
                })
                .collect::<Vec<_>>()
        };
        let mut sources = Vec::with_capacity(parameters.inputs.len());
        for (input, cached_evidence) in parameters.inputs.iter().zip(cached) {
            let evidence = match cached_evidence {
                Some(evidence) => evidence,
                None => super::evidence::query(
                    &context.connection,
                    context.case_root,
                    &input.capture,
                    context.cancel,
                )?
                .ok_or(RuntimeError::InvalidOutput)?,
            };
            sources.push(evidence);
        }
        let result = super::planning::discover_from_sources(
            &context.connection,
            context.case_root,
            &parameters.inputs,
            sources,
            context.cancel,
        )?;
        let output = super::binding::seal(activity, context, NativeCephResult::Discovery(result))?;
        self.restore(activity, &output, context)?;
        Ok(output)
    }

    fn restore(
        &self,
        activity: &ActivityDefinition,
        output: &ActivityOutput,
        _context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        let Some(NativeActivityResult::Ceph(NativeCephResult::Discovery(result))) = &output.native
        else {
            return Err(RuntimeError::InvalidOutput);
        };
        let entries = output
            .capabilities
            .get(..result.rbd.len())
            .ok_or(RuntimeError::InvalidOutput)?;
        for (entry, plan) in entries.iter().zip(&result.rbd) {
            if *entry != super::capabilities::plan_entry(plan, &activity.scope_id)? {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        let producer = activity.key()?;
        let mut state = self.state.lock().map_err(|_| super::state_error())?;
        for (entry, plan) in entries.iter().zip(&result.rbd) {
            state.plans.insert(
                entry.capability.id.clone(),
                (plan.clone(), producer.clone()),
            );
        }
        Ok(())
    }
}
