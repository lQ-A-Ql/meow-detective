use domain::evidence_lineage::{
    AssertionIdentity, EvidenceRef, LineageEntry as Entry, LineageFact,
};
use persistence_sqlite::repositories::AssertionVersionRecord;
use persistence_sqlite::repositories::EvidenceLineageRepo;

use super::{
    cursor::Continuation, cursor::ExecutionPage, EvidenceLineageQueryError as Error, Result,
};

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
        reference: reference.clone(),
        depth,
        availability,
        linked,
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
        state.buffered.push_back(Entry::Fact {
            identity: identity.clone(),
            content_sha256: record.version.content_sha256().into(),
            definition: LineageFact::from(definition),
            relation: record.relation,
            ledger_sequence: record.ledger_sequence,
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
