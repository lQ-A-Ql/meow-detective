use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, canonical_identity_digest, ActivitySubject, CapabilityKind,
    OrderingRequirement, TargetCoverage, TargetFailure, TargetResult, TargetSelector, TargetStatus,
    WorkIdentity,
};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;

use super::super::{
    frontier::{BindingPrerequisite, CapabilityEntry},
    goal_requirements::input_adapter,
    ActivityDefinition, BindingContext, BindingDecision, ExecutableDescriptor, RuntimeError,
};
use super::planning::{self, AnalysisParameters};

pub(super) fn bind(
    descriptor: ExecutableDescriptor,
    context: &BindingContext<'_>,
) -> Result<BindingDecision, RuntimeError> {
    let entry = if context
        .changed
        .native_roles
        .contains(input_adapter::GUEST_PAGE_ROLE)
    {
        context.changed
    } else {
        let page = context
            .capabilities
            .matching(&BindingPrerequisite {
                scope_id: context.changed.scope_id.clone(),
                kind: CapabilityKind::Namespace,
                native_role: input_adapter::GUEST_PAGE_ROLE.into(),
            })?
            .into_iter()
            .find(|entry| entry.capability.view_id == context.changed.capability.view_id);
        match page {
            Some(entry) => entry,
            None => return waiting(context),
        }
    };
    bind_page(descriptor, context, entry)
}

fn bind_page(
    descriptor: ExecutableDescriptor,
    context: &BindingContext<'_>,
    entry: &CapabilityEntry,
) -> Result<BindingDecision, RuntimeError> {
    let queries = context.source_queries()?;
    let repository = StructureRunRepo::new(&queries.connection);
    let producer = repository
        .capability_producer(
            &queries.owner.key,
            &queries.owner.attempt_id,
            &entry.capability.id,
        )?
        .ok_or(RuntimeError::MissingDependency)?;
    let receipt = repository
        .get_checkpoint(
            &queries.owner.key,
            &queries.owner.attempt_id,
            &producer.work_key,
            &producer.checkpoint_id,
        )?
        .ok_or(RuntimeError::InvalidOutput)?;
    let capture = context
        .source_capture_for_view(&entry.capability.view_id)?
        .ok_or(RuntimeError::InvalidDefinition)?;
    let payload = input_adapter::read_page(queries.case_root, &capture.source, &receipt)?;
    let page = payload.guest_page.ok_or(RuntimeError::InvalidOutput)?;
    if payload.capture != *capture || !payload.entries.contains(entry) {
        return Err(RuntimeError::InvalidOutput);
    }
    let TargetCoverage::Namespace(coverage) = &entry.capability.coverage else {
        return Err(RuntimeError::InvalidDefinition);
    };
    let mut target = planning::selector(&coverage.context, &coverage.root_id);
    if !planning::selected(context, capture, &target)? {
        return Ok(BindingDecision::NotMatched);
    }
    let TargetSelector::Namespace { query, .. } = &mut target else {
        return Err(RuntimeError::InvalidDefinition);
    };
    query.cursor = Some(page.ordinal.to_string());
    let mut output = coverage.clone();
    output.context.native_namespace = "analysis-results:guest-linux-artifacts".into();
    output.query_sha256 = canonical_identity_digest("analysis-result-query-v1", &target)?;
    output.pages.clear();
    let required = payload
        .entries
        .iter()
        .map(|entry| entry.capability.kind)
        .collect();
    let activity = ActivityDefinition {
        work: WorkIdentity {
            operation_id: descriptor.operation_id,
            adapter_id: descriptor.adapter_id,
            adapter_version: descriptor.adapter_version,
            goal_id: "guest-linux-artifacts".into(),
            input_capability_versions: payload
                .entries
                .iter()
                .map(|entry| entry.capability.id.clone())
                .collect(),
            selector_sha256: canonical_identity_digest("target-selector-v1", &target)?,
            version_witness_sha256: canonical_identity_digest(
                "analysis-capability-v1",
                &entry.capability,
            )?,
            scope_witness_sha256: canonical_identity_digest("analysis-scope-v1", &entry.scope_id)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: super::LayerAnalysisProfile::GuestLinuxArtifacts
                .version()
                .into(),
        },
        stage: descriptor.stage,
        subject: ActivitySubject::Target { selector: target },
        scope_id: entry.scope_id.clone(),
        required_capabilities: required,
        requested_coverage: Some(TargetCoverage::Namespace(output)),
        dependencies: BTreeSet::from([producer.work_key]),
        parameters: serde_json::to_value(AnalysisParameters {
            source: capture.source.clone(),
            native_id: coverage.root_id.clone(),
            generation_identity: coverage.context.version.native_value.clone(),
            guest_page: Some(page),
        })
        .map_err(|_| RuntimeError::InvalidDefinition)?,
    };
    activity.validate()?;
    Ok(BindingDecision::Bound(vec![activity]))
}

fn waiting(context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
    let TargetCoverage::Namespace(coverage) = &context.changed.capability.coverage else {
        return Err(RuntimeError::InvalidDefinition);
    };
    let mut target = planning::selector(&coverage.context, &coverage.root_id);
    let TargetSelector::Namespace { query, .. } = &mut target else {
        return Err(RuntimeError::InvalidDefinition);
    };
    query.cursor = Some("0".into());
    Ok(BindingDecision::RequiresEvidence {
        candidate_id: canonical_identity(
            "layer-analysis-candidate-v1",
            &("guest-linux-artifacts", &context.changed.capability.view_id),
        )?,
        prerequisites: BTreeSet::from([BindingPrerequisite {
            scope_id: context.changed.scope_id.clone(),
            kind: CapabilityKind::FileRange,
            native_role: format!(
                "guest-linux-artifacts:{}",
                context.changed.capability.view_id
            ),
        }]),
        result: Box::new(TargetResult {
            target_id: target
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            status: TargetStatus::NeedsEvidence,
            required_capabilities: BTreeSet::from([
                CapabilityKind::Namespace,
                CapabilityKind::FileRange,
            ]),
            coverage: TargetCoverage::Unresolved(target),
            evidence_ids: BTreeSet::new(),
            error: Some(TargetFailure::MissingCapabilities {
                capabilities: BTreeSet::from([CapabilityKind::FileRange]),
            }),
        }),
    })
}
