use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use domain::structure::{
    canonical_identity_digest, ActivitySubject, CapabilityIntegrity, CapabilityKind, CapabilityRef,
    StructureStage,
};
use evidence_access::datasource_service::ImageCollectionPlan;
use serde::{Deserialize, Serialize};

use super::super::{
    frontier::CapabilityEntry, ActivityDefinition, ActivityOutput, BindingContext, BindingDecision,
    ExecutableDescriptor, ExecutionContext, NativeActivityResult, RuntimeError, StructureOperation,
};
use super::{NativeInputBinding, NativeObservationResult, NativeState, NativeStoragePlan};

pub(super) struct CollectionOperation {
    pub state: Arc<Mutex<NativeState>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Parameters {
    group: String,
    inputs: Vec<NativeInputBinding>,
}

impl StructureOperation for CollectionOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        ExecutableDescriptor {
            adapter_id: "native-collection".into(),
            adapter_version: super::NATIVE_ADAPTER_VERSION.into(),
            operation_id: "bind-native-members".into(),
            stage: StructureStage::IdentityBinding,
            input_kind: CapabilityKind::MemberMetadata,
            input_role: "native-probed-source".into(),
        }
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !super::binding::needs_discovery(context) {
            return Ok(BindingDecision::NotMatched);
        }
        let state = self.state.lock().map_err(|_| super::state_error())?;
        let mut definitions = Vec::new();
        for (group, mut inputs) in super::binding::groups(context, &state)? {
            inputs.sort_by(|left, right| {
                left.frozen
                    .source()
                    .source_path
                    .cmp(&right.frozen.source().source_path)
            });
            let bindings = inputs
                .iter()
                .map(|input| input.binding.clone())
                .collect::<Vec<_>>();
            let dependencies = inputs.iter().map(|input| input.producer.clone()).collect();
            let subject = ActivitySubject::Source {
                capture: bindings[0].capture.clone(),
            };
            let mut definition = super::binding::definition(
                self.descriptor(),
                subject,
                &context.changed.scope_id,
                &bindings,
                dependencies,
                serde_json::to_value(Parameters {
                    group: group.clone(),
                    inputs: bindings.clone(),
                })
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            )?;
            definition.work.version_witness_sha256 =
                canonical_identity_digest("native-collection-inputs-v1", &(&group, &bindings))?;
            definitions.push(definition);
        }
        Ok(BindingDecision::Bound(definitions))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        super::inputs::validate_proofs(&parameters.inputs, activity, context)?;
        super::collection_scope::require_same(&context.connection, &parameters.inputs)?;
        let capture = activity
            .subject
            .source()
            .ok_or(RuntimeError::InvalidDefinition)?
            .clone();
        let scope =
            super::probe::observation_scope(&context.connection, context.case_root, &capture)?;
        let prepared = {
            let state = self.state.lock().map_err(|_| super::state_error())?;
            parameters
                .inputs
                .iter()
                .map(|input| {
                    state
                        .inputs
                        .get(&input.capability.id)
                        .filter(|prepared| prepared.binding == *input)
                        .cloned()
                        .ok_or(RuntimeError::InvalidDefinition)
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        let probed_inputs = prepared
            .iter()
            .map(|input| match input.probed.clone() {
                Some(probed) => Ok(probed),
                None => ImageCollectionPlan::probe_frozen(input.frozen.clone(), context.cancel)
                    .map(|probe| probe.probed)
                    .map_err(super::validation::collection_error),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let native = ImageCollectionPlan::from_probed(probed_inputs, context.cancel)
            .map_err(super::validation::collection_error)?;
        let result = collection_result(&native, &prepared, parameters, capture, context.cancel)?;
        let output =
            context.native_snapshot(activity, scope, NativeActivityResult::Observation(result))?;
        self.restore(activity, &output, context)?;
        Ok(output)
    }

    fn restore(
        &self,
        activity: &ActivityDefinition,
        output: &ActivityOutput,
        _context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        let Some(NativeActivityResult::Observation(result)) = &output.native else {
            return Err(RuntimeError::InvalidOutput);
        };
        let (_, plans) = expected_capabilities(result, &activity.subject, &activity.scope_id)?;
        let mut state = self.state.lock().map_err(|_| super::state_error())?;
        for (id, plan) in plans {
            state.plans.insert(id, (plan, activity.key()?));
        }
        Ok(())
    }
}

fn collection_result(
    native: &ImageCollectionPlan,
    prepared: &[super::PreparedInput],
    parameters: Parameters,
    capture: domain::structure::SourceCaptureRef,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<NativeObservationResult, RuntimeError> {
    if !["md:", "lvm:", "btrfs:"]
        .iter()
        .any(|prefix| parameters.group.starts_with(prefix))
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    let mut plans = evidence_access::storage_pools::discover_mdraid_from_collection(native, cancel)
        .map_err(super::validation::md_error)?
        .into_iter()
        .map(NativeStoragePlan::Md)
        .collect::<Vec<_>>();
    plans.extend(
        evidence_access::storage_pools::discover_volumes_from_collection(native, cancel)
            .map_err(super::validation::lvm_error)?
            .into_iter()
            .map(NativeStoragePlan::Lvm),
    );
    plans.extend(
        native
            .btrfs_pools()
            .iter()
            .cloned()
            .map(NativeStoragePlan::Btrfs),
    );
    let references = plans
        .into_iter()
        .map(|plan| super::inputs::bind_plan(plan, prepared))
        .collect::<Result<Vec<_>, _>>()?;
    let anchor = prepared
        .iter()
        .find(|input| input.binding.capture == capture)
        .ok_or(RuntimeError::InvalidDefinition)?;
    let observations = native
        .native_observations(
            &anchor.frozen.source().source_path,
            &anchor.frozen.source().source_kind,
        )
        .map_err(super::validation::collection_error)?
        .to_vec();
    let member_probe = native
        .member_probe(
            0,
            &anchor.frozen.source().source_path,
            &anchor.frozen.source().source_kind,
        )
        .map_err(super::validation::collection_error)?;
    Ok(NativeObservationResult {
        kind: super::NativeObservationKind::Collection,
        capture,
        inputs: parameters.inputs,
        probe: serde_json::json!({
            "group": parameters.group, "planCount": references.len(),
            "nativeProbe": member_probe,
            "nativeCollection": native.catalog_snapshot().map_err(super::validation::collection_error)?,
            "sourceKind": anchor.frozen.source().source_kind,
        }),
        observations,
        plans: references,
    })
}

type CollectionCapabilities = (
    Vec<CapabilityEntry>,
    Vec<(String, super::NativePlanReference)>,
);

pub(super) fn expected_capabilities(
    result: &NativeObservationResult,
    subject: &ActivitySubject,
    scope_id: &str,
) -> Result<CollectionCapabilities, RuntimeError> {
    let mut capabilities = Vec::new();
    let mut plans = Vec::new();
    for plan in &result.plans {
        let capability = CapabilityRef::new(
            subject
                .identity()
                .map_err(|_| RuntimeError::InvalidOutput)?,
            result.inputs[0].capability.view_id.clone(),
            CapabilityKind::MemberMetadata,
            result.capture.source.revision,
            CapabilityIntegrity::NativeVerified {
                verifier_id: "native-collection".into(),
                witness_sha256: canonical_identity_digest(
                    "native-storage-plan-reference-v1",
                    plan,
                )?,
            },
            result.inputs[0].capability.coverage.clone(),
        )
        .map_err(|_| RuntimeError::InvalidOutput)?;
        plans.push((capability.id.clone(), plan.clone()));
        capabilities.push(CapabilityEntry {
            capability,
            scope_id: scope_id.into(),
            native_roles: BTreeSet::from(["native-derived-plan".into()]),
        });
    }
    capabilities.extend(super::catalog_input::collection_candidates(
        result, scope_id,
    )?);
    Ok((capabilities, plans))
}
