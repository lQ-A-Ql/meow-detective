use domain::{
    evidence_lineage::{
        Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, SupportGroup, SupportMember,
        SupportSemantics,
    },
    structure::{ByteRangeSet, NativeReadTraceKind, ReadOperationNode, VerificationReceipt},
};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::super::super::{
    definition::{semantic_version, Fact},
    pages::{LineageBinding, PreparedFact},
    LineagePublicationError, LineagePublicationResult,
};
use super::super::spool::{Content, Event, PreparationBudget};
use super::{cache::CachedContent, members};
use crate::structure_runtime::{
    native_read_trace::{NativeTraceOutcome, VerifiedNativeTracePlan},
    ActivityDefinition,
};

pub(super) fn build(
    activity: &ActivityDefinition,
    receipt: &VerificationReceipt,
    binding: &LineageBinding,
    budget: &PreparationBudget<'_, '_>,
    event: &Event,
    plan: &VerifiedNativeTracePlan,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
) -> LineagePublicationResult<Option<Content>> {
    let spool = budget.spool();
    let record = &event.record;
    let NativeTraceOutcome::Succeeded { result } = &record.outcome else {
        return Err(LineagePublicationError::Binding);
    };
    let node = plan
        .operations
        .iter()
        .find(|node| node.id == record.attempt.operation_id)
        .ok_or(LineagePublicationError::Binding)?;
    let (mut groups, dependencies) = if record.attempt.native_reads.is_some() {
        (
            super::observed::groups(connection, receipt, &record.attempt, &node.operation)?,
            vec![],
        )
    } else if let Some(previous) = result.cached_from {
        let Some(cached) = super::cache::resolve(spool, event, previous)? else {
            return Ok(None);
        };
        match cached {
            CachedContent::Reused(content) => return Ok(Some(*content)),
            CachedContent::Partial(group, previous) => (vec![*group], vec![previous]),
        }
    } else if record.attempt.kind == NativeReadTraceKind::Leaf {
        (vec![leaf(connection, event)?], vec![])
    } else {
        let Some(children) = members::children(budget, event)? else {
            return Ok(None);
        };
        let Some(groups) =
            super::groups::for_operation(receipt, event, &node.operation, &children)?
        else {
            return Ok(None);
        };
        let dependencies = children
            .iter()
            .map(|child| child.event.record.attempt.sequence)
            .collect();
        (groups, dependencies)
    };
    if let Some(metadata) = super::super::versions::hole_support(
        &receipt.source_revision.case_id,
        &node.operation,
        members::buffer_scope(record.attempt.range.length())?,
    )? {
        groups.push(metadata);
    }
    let fact = make_fact(activity, receipt, binding, event, node, groups)?;
    Ok(Some(Content {
        fact,
        emit: true,
        aggregate: None,
        dependencies,
        expansion: plan.expansion.clone(),
        root_operation_id: plan.root_operation_id.clone(),
    }))
}

fn make_fact(
    activity: &ActivityDefinition,
    receipt: &VerificationReceipt,
    binding: &LineageBinding,
    event: &Event,
    node: &ReadOperationNode,
    groups: Vec<SupportGroup>,
) -> LineagePublicationResult<PreparedFact> {
    let record = &event.record;
    let NativeTraceOutcome::Succeeded { result } = &record.outcome else {
        return Err(LineagePublicationError::Binding);
    };
    let subject = EvidenceRef::target(
        binding.receipt.generation().clone(),
        activity
            .subject
            .target()
            .ok_or(LineagePublicationError::Binding)?
            .identity()
            .map_err(|_| LineagePublicationError::Binding)?,
    )?;
    let mut payload = serde_json::json!({
        "planSha256":record.attempt.plan_sha256,"operationId":record.attempt.operation_id,
        "viewId":node.view_id,"range":record.attempt.range,
        "outputBytes":record.attempt.range.length(),"outputSha256":result.output_sha256,
        "supportCoordinates":"operation_output_bytes","selection":result.selection,
    });
    if let domain::structure::ReadOperation::NativeZero {
        reason,
        evidence_sha256,
        ..
    } = &node.operation
    {
        payload["nativeZero"] =
            serde_json::json!({"reason":reason,"evidenceSha256":evidence_sha256});
    }
    let inputs = inputs(&receipt.source_revision.case_id, &groups)?;
    let fact = Fact {
        subject,
        predicate: "native-operation-content",
        native_identity: Some(serde_json::to_string(&(
            &record.attempt.plan_sha256,
            &record.attempt.operation_id,
            record.attempt.range,
        ))?),
        scope: EvidenceScope::bytes(receipt.ranges.clone())?,
        inputs,
        support_groups: groups,
        native_versions: node
            .operation
            .mapping()
            .map_or_else(Vec::new, |mapping| mapping.native_versions.clone()),
        confidence: Confidence::Corroborated,
        rule: "executed-native-content-support-v1",
        relation: LineageRelationKind::ContentDependency,
        verification: super::super::verification(receipt),
        coverage: None,
        payload,
        record: Some(serde_json::json!({"event":record,"page":event.page,"offset":event.offset})),
    };
    Ok(PreparedFact {
        version: semantic_version(binding, &fact)?,
        relation: fact.relation,
        verification: fact.verification,
        coverage: None,
        record: fact.record,
    })
}

fn leaf(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    event: &Event,
) -> LineagePublicationResult<SupportGroup> {
    let attempt = &event.record.attempt;
    let backing = attempt
        .backing
        .as_ref()
        .ok_or(LineagePublicationError::Binding)?;
    let (revision, content) = SourceRevisionRepo::new(connection).current(
        &backing.capture.source.case_id,
        &backing.capture.source.source_id,
    )?;
    if revision != backing.capture.source
        || content.acquisition_id != backing.capture.acquisition_id
    {
        return Err(LineagePublicationError::Binding);
    }
    Ok(SupportGroup::new(
        members::buffer_scope(attempt.range.length())?,
        SupportSemantics::AllRequired,
        vec![SupportMember::new(
            EvidenceRef::source_revision(backing.capture.source.clone())?,
            attempt.role.clone(),
            EvidenceScope::bytes(
                ByteRangeSet::new(content.logical_size, [attempt.range])
                    .map_err(|_| LineagePublicationError::Binding)?,
            )?,
            attempt.slot,
        )?],
    )?)
}

fn inputs(case_id: &str, groups: &[SupportGroup]) -> LineagePublicationResult<Vec<EvidenceRef>> {
    let mut values = std::collections::BTreeMap::new();
    for member in groups.iter().flat_map(|group| group.members()) {
        values.insert(member.evidence().canonical_id()?, member.evidence().clone());
    }
    for group in groups {
        if let SupportSemantics::NativeRecovery {
            version_conditions, ..
        } = group.semantics()
        {
            for condition in version_conditions {
                let reference = EvidenceRef::object_version(case_id, condition.clone())?;
                values.insert(reference.canonical_id()?, reference);
            }
        }
    }
    Ok(values.into_values().collect())
}
