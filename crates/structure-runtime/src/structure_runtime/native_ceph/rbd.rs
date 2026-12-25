use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use domain::structure::StructureStage;
use serde::{Deserialize, Serialize};

use super::super::{
    ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
    ExecutionContext, RuntimeError, StructureOperation,
};
use super::{NativeCephResult, NativeCephState, NativeRbdPlan};

pub(super) struct CephRbdOperation {
    pub state: Arc<Mutex<NativeCephState>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Parameters {
    plan_capability_id: String,
    plan_sha256: String,
}

impl StructureOperation for CephRbdOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        super::binding::descriptor(
            "native-ceph-rbd",
            "materialize-rbd-image",
            super::NATIVE_CEPH_RBD_PLAN_ROLE,
            StructureStage::AtomicPublication,
        )
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !super::binding::needed(context) {
            return Ok(BindingDecision::NotMatched);
        }
        let state = self.state.lock().map_err(|_| super::state_error())?;
        let (plan, producer) = state
            .plans
            .get(&context.changed.capability.id)
            .ok_or(RuntimeError::InvalidDefinition)?;
        if context.request.targets.is_empty()
            && plan.coverage.state
                == ceph_reconstruction::ceph_reconstruction::InventoryCoverageState::Incomplete
        {
            if !context
                .source_queries
                .as_ref()
                .is_some_and(|queries| queries.settling_inventory)
            {
                return Ok(BindingDecision::AwaitInventory);
            }
            // Cumulative discovery emits a plan for every arriving OSD. Only
            // the maximal plans should become missing-member activities.
            if state
                .plans
                .values()
                .any(|(candidate, _)| extends_plan(plan, candidate))
            {
                return Ok(BindingDecision::NotMatched);
            }
        }
        let mut definition = super::binding::definition(
            self.descriptor(),
            &context.changed.scope_id,
            &plan.inputs,
            BTreeSet::from([producer.clone()]),
            serde_json::to_value(Parameters {
                plan_capability_id: context.changed.capability.id.clone(),
                plan_sha256: domain::structure::canonical_identity_digest(
                    "native-ceph-rbd-plan-v1",
                    plan,
                )?,
            })
            .map_err(|_| RuntimeError::InvalidDefinition)?,
        )?;
        definition.subject = domain::structure::ActivitySubject::Source {
            capture: plan.anchor.clone(),
        };
        definition.work.selector_sha256 = definition
            .subject
            .selector_digest()
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        definition
            .work
            .input_capability_versions
            .insert(context.changed.capability.id.clone());
        if !plan.coverage.is_complete() {
            let target = rbd_plan_target(plan)?;
            definition.subject = domain::structure::ActivitySubject::Target { selector: target };
            definition.work.selector_sha256 = definition
                .subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?;
            definition
                .required_capabilities
                .insert(domain::structure::CapabilityKind::BlockRange);
            definition.requested_coverage = Some(super::super::registered::requested_coverage(
                plan.logical_size,
                domain::structure::ByteRange::new(0, plan.logical_size)
                    .map_err(|_| RuntimeError::InvalidDefinition)?,
            ));
        }
        definition.validate()?;
        Ok(BindingDecision::Bound(vec![definition]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        let plan = self
            .state
            .lock()
            .map_err(|_| super::state_error())?
            .plans
            .get(&parameters.plan_capability_id)
            .map(|(plan, _)| plan.clone())
            .ok_or(RuntimeError::InvalidDefinition)?;
        if parameters.plan_sha256
            != domain::structure::canonical_identity_digest("native-ceph-rbd-plan-v1", &plan)?
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        super::binding::validate_inputs(&plan.inputs, activity, context)?;
        if !plan.coverage.is_complete() {
            return Err(if plan.coverage.is_conflicted() {
                super::errors::changed()
            } else {
                super::errors::missing(domain::structure::EvidenceRequirement::Member)
            });
        }
        let mut writer =
            persistence_sqlite::CaseWriteSession::open_existing(&context.case_root.join("app.db"))?;
        context.require_running_activity(&writer, activity)?;
        let input_proofs = activity
            .work
            .input_capability_versions
            .iter()
            .map(|id| {
                context
                    .input_proofs
                    .get(id)
                    .ok_or(RuntimeError::InvalidDefinition)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let guards = input_proofs
            .iter()
            .map(|proof| proof.publication_guard())
            .collect::<Vec<_>>();
        let source = source_kernel::source_runtime::SourcePublicationFence::with_case_guards(
            &mut writer,
            guards,
            |writer| {
                super::scope::register(writer, activity, context, &plan)?;
                materialize(writer, activity, context, &plan)
            },
        )?;
        context.require_running_activity(&writer, activity)?;
        let result = super::publication::query(
            &writer,
            context.case_root,
            &source.data_source.id,
            plan,
            context.cancel,
        )?;
        super::binding::seal(activity, context, NativeCephResult::Rbd(Box::new(result)))
    }
}

fn extends_plan(plan: &NativeRbdPlan, candidate: &NativeRbdPlan) -> bool {
    if candidate.inputs.len() <= plan.inputs.len()
        || candidate.image_id != plan.image_id
        || candidate.data_pool_id != plan.data_pool_id
        || candidate.descriptor_sha256 != plan.descriptor_sha256
    {
        return false;
    }
    let strictly_sorted = |inputs: &[super::super::native_discovery::NativeInputBinding]| {
        inputs.windows(2).all(|pair| {
            pair[0].capture.source.source_id.as_str() < pair[1].capture.source.source_id.as_str()
        })
    };
    if strictly_sorted(&plan.inputs) && strictly_sorted(&candidate.inputs) {
        let mut candidate_iter = candidate.inputs.iter();
        return plan
            .inputs
            .iter()
            .all(|input| candidate_iter.any(|candidate_input| candidate_input == input));
    }
    plan.inputs
        .iter()
        .all(|input| candidate.inputs.contains(input))
}

pub fn rbd_plan_target(
    plan: &NativeRbdPlan,
) -> Result<domain::structure::TargetSelector, RuntimeError> {
    Ok(domain::structure::TargetSelector::Block {
        view_id: domain::structure::canonical_identity(
            "native-ceph-rbd-planned-view-v1",
            &(&plan.ceph_scope_id, &plan.descriptor_sha256, &plan.policy),
        )?,
        range: domain::structure::ByteRange::new(0, plan.logical_size)
            .map_err(|_| RuntimeError::InvalidDefinition)?,
    })
}

fn materialize(
    writer: &mut persistence_sqlite::CaseWriteSession,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    plan: &NativeRbdPlan,
) -> Result<source_reconstruction::derived_source_service::MaterializedRbdSource, RuntimeError> {
    use source_reconstruction::derived_source_service::load_rbd_input_for_image;
    use source_reconstruction::derived_source_service::materialize_rbd_source_from_inputs;
    use source_reconstruction::derived_source_service::AuthorizedRbdMaterialization;
    let case_id = domain::CaseId(context.request.case_id.clone());
    let ids = plan
        .inputs
        .iter()
        .map(|input| domain::DataSourceId(input.capture.source.source_id.clone()))
        .collect::<Vec<_>>();
    let inputs = load_rbd_input_for_image(
        writer,
        context.case_root,
        &case_id,
        &ids,
        &plan.image_id,
        context.cancel,
    )
    .map_err(super::errors::derived)?;
    let descriptor = inputs
        .descriptors
        .iter()
        .find(|descriptor| descriptor.metadata.id == plan.image_id)
        .ok_or(RuntimeError::InvalidOutput)?;
    if super::planning::plan(
        context.case_root,
        &plan.ceph_scope_id,
        &plan.anchor,
        &plan.inputs,
        &inputs,
        descriptor,
    )? != *plan
    {
        return Err(super::errors::changed());
    }
    let guard = |connection: persistence_sqlite::CaseReadView<'_>| {
        let validation = || -> Result<(), RuntimeError> {
            context.require_running_activity(&connection, activity)?;
            super::binding::validate_inputs(&plan.inputs, activity, context)?;
            Ok(())
        };
        validation().map_err(|error| {
            persistence_source::publication::StructurePublicationError::Validation(
                error.to_string(),
            )
        })
    };
    source_reconstruction::cluster_service::write_ceph_scope_coverage_report(
        context.case_root,
        &plan.ceph_scope_id,
        &plan.coverage,
    )
    .map_err(super::errors::native)?;
    materialize_rbd_source_from_inputs(AuthorizedRbdMaterialization {
        connection: writer,
        root: context.case_root,
        case_id: &case_id,
        scope_id: &domain::CephScopeId(plan.ceph_scope_id.clone()),
        inputs: &inputs,
        descriptor,
        policy: &plan.policy,
        coverage: &plan.coverage,
        guard: &guard,
        cancel: context.cancel,
        deadline_unix_ms: context.request.resource_policy.deadline_unix_ms,
    })
    .map_err(super::errors::derived)
}
