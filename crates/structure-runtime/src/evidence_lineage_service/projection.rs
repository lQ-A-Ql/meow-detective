use domain::evidence_lineage::{
    AssertionIdentity, EvidenceRef, LineageDirection, LineageRelationKind,
};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    AssertionVersionRecord, EvidenceLineageRepo,
};
use serde::Serialize;
use transport::dto::evidence_lineage::{
    EvidenceLineageDirectionDto as Direction, EvidenceLineageEntryDto as Entry,
    EvidenceLineageRelationDto as Relation,
};

use super::{
    cursor::Continuation, cursor::ExecutionPage, EvidenceLineageQueryError as Error, Result,
};

pub(super) fn json(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|_| Error::InvalidStoredRecord)
}

pub(super) fn direction(value: Direction) -> LineageDirection {
    match value {
        Direction::Forward => LineageDirection::Forward,
        Direction::Reverse => LineageDirection::Reverse,
    }
}

pub(super) fn relation(value: Relation) -> LineageRelationKind {
    match value {
        Relation::ContentDependency => LineageRelationKind::ContentDependency,
        Relation::RequiredInput => LineageRelationKind::RequiredInput,
        Relation::SelectedReplica => LineageRelationKind::SelectedReplica,
        Relation::NativeRecovery => LineageRelationKind::NativeRecovery,
        Relation::Observation => LineageRelationKind::Observation,
        Relation::DeploymentControl => LineageRelationKind::DeploymentControl,
        Relation::Corroboration => LineageRelationKind::Corroboration,
        Relation::Conflict => LineageRelationKind::Conflict,
    }
}

pub(super) fn public_relation(value: LineageRelationKind) -> Relation {
    match value {
        LineageRelationKind::ContentDependency => Relation::ContentDependency,
        LineageRelationKind::RequiredInput => Relation::RequiredInput,
        LineageRelationKind::SelectedReplica => Relation::SelectedReplica,
        LineageRelationKind::NativeRecovery => Relation::NativeRecovery,
        LineageRelationKind::Observation => Relation::Observation,
        LineageRelationKind::DeploymentControl => Relation::DeploymentControl,
        LineageRelationKind::Corroboration => Relation::Corroboration,
        LineageRelationKind::Conflict => Relation::Conflict,
    }
}

pub(super) fn node(
    repo: &EvidenceLineageRepo<'_>,
    reference: &EvidenceRef,
    depth: u16,
) -> Result<Entry> {
    let id = reference
        .canonical_id()
        .map_err(|_| Error::InvalidStoredRecord)?;
    let linked = repo.reference(reference.case_id(), &id)?.is_some();
    let availability = repo.availability_with(reference, super::evaluator::unavailable)?;
    Ok(Entry::Node {
        reference_json: json(reference)?,
        depth,
        availability_json: json(&availability)?,
        linked,
        summary: super::display::node(reference, &availability)?,
    })
}

pub(super) fn fact(
    repo: &EvidenceLineageRepo<'_>,
    state: &mut Continuation,
    identity: &AssertionIdentity,
    include_execution: bool,
) -> Result<Option<AssertionVersionRecord>> {
    let Some(record) = repo.version(identity.case_id(), identity.version_id())? else {
        return Ok(None);
    };
    if record.version.identity() != identity {
        return Err(Error::InvalidStoredRecord);
    }
    if record.ledger_sequence > state.snapshot.high_water() {
        return Ok(None);
    }
    if state.facts.insert(identity.version_id().into()) {
        let definition = record.version.definition();
        let public = serde_json::json!({
            "caseId": definition.case_id,
            "logicalKey": definition.logical_key,
            "subject": definition.subject,
            "predicate": definition.predicate,
            "scope": definition.scope,
            "nativeVersions": definition.native_versions,
            "fixedInputs": definition.fixed_inputs,
            "supportGroups": definition.support_groups,
            "confidence": definition.confidence,
            "assessmentRule": definition.assessment_rule,
            "parserId": definition.parser_id,
            "parserVersion": definition.parser_version,
            "policyVersion": definition.policy_version,
        });
        state.buffered.push_back(Entry::Fact {
            identity_json: json(identity)?,
            content_sha256: record.version.content_sha256().into(),
            definition_json: json(&public)?,
            relation: public_relation(record.relation),
            ledger_sequence: record.ledger_sequence.to_string(),
            summary: super::display::fact(&record)?,
        });
    }
    if include_execution {
        execution(
            state,
            EvidenceRef::assertion(identity.clone()).map_err(|_| Error::InvalidStoredRecord)?,
        )?;
    }
    Ok(Some(record))
}

pub(super) fn execution(state: &mut Continuation, subject: EvidenceRef) -> Result<()> {
    let key = subject
        .canonical_id()
        .map_err(|_| Error::InvalidStoredRecord)?;
    if state.execution_subjects.insert(key) {
        state.executions.push_back(ExecutionPage {
            subject,
            after: None,
        });
    }
    Ok(())
}
