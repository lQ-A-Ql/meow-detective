use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use domain::structure::StructureStage;

use super::super::{
    native_discovery::NativeInputBinding, ActivityDefinition, ActivityOutput, BindingContext,
    BindingDecision, ExecutableDescriptor, ExecutionContext, NativeActivityResult, RuntimeError,
    StructureOperation,
};
use super::{NativeCephResult, NativeCephState, SourceBinding};

pub(super) struct CephSourceOperation {
    pub state: Arc<Mutex<NativeCephState>>,
}

impl StructureOperation for CephSourceOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        super::binding::descriptor(
            "native-ceph-source",
            "inspect-published-ceph-source",
            super::NATIVE_CEPH_PUBLISHED_ROLE,
            StructureStage::BoundedDiscovery,
        )
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !super::binding::needed(context) {
            return Ok(BindingDecision::NotMatched);
        }
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Ok(BindingDecision::NotMatched);
        };
        let input = NativeInputBinding {
            capture: capture.clone(),
            capability: context.changed.capability.clone(),
        };
        Ok(BindingDecision::Bound(vec![super::binding::definition(
            self.descriptor(),
            &context.changed.scope_id,
            std::slice::from_ref(&input),
            BTreeSet::new(),
            serde_json::to_value(&input).map_err(|_| RuntimeError::InvalidDefinition)?,
        )?]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let input: NativeInputBinding = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        super::binding::validate_inputs(std::slice::from_ref(&input), activity, context)?;
        context.require_running_activity(&context.connection, activity)?;
        let evidence = super::evidence::query(
            &context.connection,
            context.case_root,
            &input.capture,
            context.cancel,
        )?
        .ok_or_else(|| {
            super::errors::missing(domain::structure::EvidenceRequirement::NativeVersionWitness)
        })?;
        super::planning::cluster_identity(std::slice::from_ref(&evidence))?;
        let result = NativeCephResult::Source {
            inputs: vec![input],
            evidence,
        };
        let output = super::binding::seal(activity, context, result)?;
        self.restore(activity, &output, context)?;
        Ok(output)
    }

    fn restore(
        &self,
        activity: &ActivityDefinition,
        output: &ActivityOutput,
        context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        let Some(NativeActivityResult::Ceph(NativeCephResult::Source { evidence, .. })) =
            &output.native
        else {
            return Err(RuntimeError::InvalidOutput);
        };
        let entry = output
            .capabilities
            .iter()
            .find(|entry| entry.native_roles.contains(super::NATIVE_CEPH_SOURCE_ROLE))
            .ok_or(RuntimeError::InvalidOutput)?;
        self.state
            .lock()
            .map_err(|_| super::state_error())?
            .sources
            .insert(
                entry.capability.id.clone(),
                SourceBinding {
                    input: NativeInputBinding {
                        capture: evidence.capture.clone(),
                        capability: entry.capability.clone(),
                    },
                    evidence: evidence.clone(),
                    producer: activity.key()?,
                    scope_id: activity.scope_id.clone(),
                    import_set_id: super::super::native_discovery::collection_scope::import_set(
                        &context.connection,
                        &evidence.capture,
                    )?,
                },
            );
        Ok(())
    }
}
