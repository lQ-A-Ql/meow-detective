use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, ByteCoverage, ByteRange, ByteRangeSet, CapabilityIntegrity, CapabilityKind,
    CapabilityRef, ReadDemand, ReadIntent, ReadOperation, ReadVerification, SourceCaptureRef,
    StructureGoal, StructureStage, TargetCoverage, TargetSelector, VersionSelection,
};
use evidence_access::structure_access::{
    prepare_registered_read_operations, verify_registered_access_with_prepared,
    verify_registered_access_with_scope, RegisteredAccessRequest, RegisteredPreparedPlan,
    TargetAccessError,
};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::super::{
    frontier::CapabilityEntry, ActivityDefinition, ActivityOutput, BindingContext, BindingDecision,
    ExecutableDescriptor, ExecutionContext, RuntimeError, StructureOperation,
};
use super::{
    definition::{definition, requested_coverage},
    RegisteredParameters, ADAPTER, FREEZE, VERSION,
};

pub(super) struct RegisteredRangeOperation;

impl StructureOperation for RegisteredRangeOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        ExecutableDescriptor {
            adapter_id: ADAPTER.into(),
            adapter_version: VERSION.into(),
            operation_id: FREEZE.into(),
            stage: StructureStage::SourceFreeze,
            input_kind: CapabilityKind::AcquiredBytes,
            input_role: "acquired-source".into(),
        }
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        Ok(self.bind_page(context, 0, usize::MAX)?.decision)
    }

    fn bind_page(
        &self,
        context: &BindingContext<'_>,
        position: u32,
        limit: usize,
    ) -> Result<super::super::BindingPage, RuntimeError> {
        let not_matched = || super::super::BindingPage {
            decision: BindingDecision::NotMatched,
            next_position: None,
        };
        if !requires_range(context.request) {
            return Ok(not_matched());
        }
        let entry = context.changed;
        match &context.request.version_selection {
            VersionSelection::Current => {}
            VersionSelection::Exact { view_id } if view_id == &entry.capability.view_id => {}
            VersionSelection::Exact { .. } => return Ok(not_matched()),
            VersionSelection::Historical { .. } => return Ok(not_matched()),
        }
        let source = context
            .admitted_captures
            .values()
            .find(|capture| {
                canonical_identity("registered-source-view-v1", *capture)
                    .is_ok_and(|id| id == entry.capability.view_id)
            })
            .ok_or(RuntimeError::InvalidDefinition)?;
        bind_target_page(context, self.descriptor(), source, position, limit)
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let parameters: RegisteredParameters = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        let Some(TargetSelector::Block { range, view_id }) = activity.subject.target() else {
            return Err(RuntimeError::InvalidDefinition);
        };
        let range = *range;
        let (current, source) = SourceRevisionRepo::new(&context.connection)
            .current(&parameters.source.case_id, &parameters.source.source_id)?;
        if current != parameters.source {
            return Err(super::derived::conflict(
                domain::structure::ConflictReason::InputChanged,
            ));
        }
        let capture = context
            .request
            .source_scope
            .iter()
            .find(|capture| {
                capture.source == parameters.source
                    && capture.acquisition_id == source.acquisition_id
            })
            .ok_or(RuntimeError::InvalidDefinition)?;
        if *view_id != canonical_identity("registered-source-view-v1", capture)?
            || parameters.target_size != source.logical_size
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        let scope = context
            .resources
            .source_scope(&context.connection, context.case_root, &parameters.source)
            .map_err(target_error)?;
        let prepared = prepare_registered_read_operations(
            &context.connection,
            context.case_root,
            scope,
            range,
            context.cancel,
        )
        .map_err(super::derived_plan::mapping_error)?;
        let plan = prepared.plan().clone();
        let proof = verify_range(
            activity,
            context,
            &parameters,
            range,
            VERSION,
            Some(prepared),
        )?;
        let manifest_sha256 = plan
            .operations
            .iter()
            .find(|node| node.id == plan.root_operation_id)
            .and_then(|node| match &node.operation {
                ReadOperation::ReadBackingRange { backing, .. } => {
                    backing.content_manifest_sha256.clone()
                }
                _ => None,
            })
            .ok_or(RuntimeError::InvalidDefinition)?;
        let integrity = CapabilityIntegrity::ContentVerified {
            manifest_sha256,
            content_sha256: proof.receipt().output_sha256.clone(),
        };
        let mut output = range_output(activity, parameters, range, proof, integrity)?;
        output.read_plan = Some(plan);
        Ok(output)
    }
}

pub(super) fn requires_range(request: &domain::structure::StructureRequest) -> bool {
    request
        .targets
        .iter()
        .any(|target| matches!(target, TargetSelector::Block { .. }))
        || request.goals.contains(&StructureGoal::RangeRead)
        || request.goals.contains(&StructureGoal::DeepVerify)
        || (request.goals.contains(&StructureGoal::Inventory)
            && !request.analysis_profiles.contains("native-import"))
}

pub(super) fn bind_target_page(
    context: &BindingContext<'_>,
    descriptor: ExecutableDescriptor,
    source: &SourceCaptureRef,
    position: u32,
    limit: usize,
) -> Result<super::super::BindingPage, RuntimeError> {
    let entry = context.changed;
    let TargetCoverage::Bytes(coverage) = &entry.capability.coverage else {
        return Err(RuntimeError::InvalidDefinition);
    };
    let default = if context.request.targets.is_empty()
        && context.request.goals.contains(&StructureGoal::Inventory)
    {
        Some(TargetSelector::Block {
            view_id: entry.capability.view_id.clone(),
            range: ByteRange::new(0, coverage.target_size.min(4096))
                .map_err(|_| RuntimeError::InvalidDefinition)?,
        })
    } else {
        None
    };
    let mut targets = context.request.targets.iter()
        .chain(default.iter())
        .enumerate()
        .skip(position as usize)
        .filter(|(_, target)| {
            context.target_selected(target)
                && matches!(target, TargetSelector::Block { view_id, .. } if view_id == &entry.capability.view_id)
        })
        .peekable();
    let mut page = Vec::new();
    let mut bytes = 0u64;
    while page.len() < limit {
        let Some((index, target)) = targets.next() else {
            break;
        };
        let TargetSelector::Block { range, .. } = target else {
            unreachable!()
        };
        range
            .validate(coverage.target_size)
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        let parameters = RegisteredParameters {
            source: source.source.clone(),
            target_size: coverage.target_size,
        };
        let definition = definition(
            descriptor.clone(),
            entry,
            target.clone(),
            requested_coverage(coverage.target_size, *range),
            serde_json::to_value(parameters)?,
            &context.request.goals,
        )?;
        let required = bytes + serde_json::to_vec(&definition)?.len() as u64;
        if required > context.request.resource_policy.page_bytes {
            if page.is_empty() {
                return Err(RuntimeError::resource_limit(
                    domain::structure::ResourceKind::Bytes,
                    required,
                    context.request.resource_policy.page_bytes,
                ));
            }
            return Ok(super::super::BindingPage {
                decision: BindingDecision::Bound(page),
                next_position: Some(index as u32),
            });
        }
        bytes = required;
        page.push(definition);
    }
    Ok(super::super::BindingPage {
        decision: BindingDecision::Bound(page),
        next_position: targets.peek().map(|(index, _)| *index as u32),
    })
}

pub(super) fn verify_range(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    parameters: &RegisteredParameters,
    range: ByteRange,
    adapter_version: &str,
    prepared: Option<RegisteredPreparedPlan>,
) -> Result<
    std::sync::Arc<source_kernel::source_runtime::verification::ValidatedReceipt>,
    RuntimeError,
> {
    let (current, source) = SourceRevisionRepo::new(&context.connection)
        .current(&parameters.source.case_id, &parameters.source.source_id)?;
    if current != parameters.source || parameters.target_size != source.logical_size {
        return Err(super::derived::conflict(
            domain::structure::ConflictReason::InputChanged,
        ));
    }
    let demand = ReadDemand::new(
        parameters.source.clone(),
        format!(
            "source-revision:{}:{}",
            parameters.source.source_id, parameters.source.revision
        ),
        ReadIntent::ContentRead,
        ByteRangeSet::new(parameters.target_size, [range])
            .map_err(|_| RuntimeError::InvalidDefinition)?,
        context.request.resource_policy.priority,
        context.request.resource_policy.deadline_unix_ms,
        true,
        vec![activity.key()?],
        ReadVerification::ContentDigest,
    )
    .map_err(|_| RuntimeError::InvalidDefinition)?
    .with_attempt(domain::structure::StructureAttemptRef {
        attempt_id: context.owner.attempt_id.clone(),
        owner: context.owner.owner_id.clone(),
    })
    .map_err(|_| RuntimeError::InvalidDefinition)?;
    let expected = (range.start() == 0 && range.length() == parameters.target_size)
        .then_some(source.logical_sha256.as_deref())
        .flatten();
    let request = RegisteredAccessRequest {
        demand,
        file_id: None,
    };
    if prepared.is_none() {
        let kind = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(
            &context.connection,
        )
        .source_kind(&domain::DataSourceId(parameters.source.source_id.clone()))?;
        if kind != domain::DataSourceKind::CephRbd {
            return Err(RuntimeError::InvalidDefinition);
        }
    }
    let proof = if let Some(prepared) = prepared {
        verify_registered_access_with_prepared(
            &context.connection,
            context.case_root,
            request,
            prepared,
            context.batch,
            adapter_version,
            expected,
            false,
            context.cancel,
        )
        .map_err(target_error)?
    } else {
        let scope = context
            .resources
            .source_scope(&context.connection, context.case_root, &parameters.source)
            .map_err(target_error)?;
        verify_registered_access_with_scope(
            &context.connection,
            context.case_root,
            request,
            None,
            scope,
            context.batch,
            adapter_version,
            expected,
            false,
            context.cancel,
        )
        .map_err(target_error)?
    };
    Ok(proof)
}

pub(super) fn range_output(
    activity: &ActivityDefinition,
    parameters: RegisteredParameters,
    range: ByteRange,
    proof: std::sync::Arc<source_kernel::source_runtime::verification::ValidatedReceipt>,
    integrity: CapabilityIntegrity,
) -> Result<ActivityOutput, RuntimeError> {
    let coverage = TargetCoverage::Bytes(ByteCoverage {
        target_size: parameters.target_size,
        requested: if parameters.target_size == 0 {
            vec![]
        } else {
            vec![range]
        },
        verified: if parameters.target_size == 0 {
            vec![]
        } else {
            vec![range]
        },
        native_holes: vec![],
        unknown: vec![],
        unreadable: vec![],
    });
    let target = activity
        .subject
        .target()
        .ok_or(RuntimeError::InvalidDefinition)?;
    let capability = CapabilityRef::new(
        target
            .identity()
            .map_err(|_| RuntimeError::InvalidDefinition)?,
        target.view_id().into(),
        CapabilityKind::BlockRange,
        parameters.source.revision,
        integrity,
        coverage,
    )
    .map_err(|_| RuntimeError::InvalidOutput)?;
    Ok(ActivityOutput {
        proof: std::sync::Arc::new(super::super::ActivityProof::Range(proof)),
        capabilities: vec![CapabilityEntry {
            capability,
            scope_id: activity.scope_id.clone(),
            native_roles: BTreeSet::from(["verified-block".into()]),
        }],
        target_results: vec![],
        analysis: None,
        native: None,
        read_plan: None,
    })
}

pub(in crate::structure_runtime) fn target_error(error: TargetAccessError) -> RuntimeError {
    use domain::structure::{CancellationScope, MetadataFailure};
    match error {
        TargetAccessError::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
        TargetAccessError::Io(error) => super::super::proof_state::classify(error),
        TargetAccessError::UnsupportedTarget => {
            RuntimeError::unsupported(CapabilityKind::BlockRange)
        }
        TargetAccessError::Database(persistence_sqlite::DbError::SourceRevisionChanged) => {
            super::derived::conflict(domain::structure::ConflictReason::InputChanged)
        }
        TargetAccessError::Database(error) => RuntimeError::Database(error),
        _ => RuntimeError::corrupt(MetadataFailure::InvalidStructure),
    }
}
