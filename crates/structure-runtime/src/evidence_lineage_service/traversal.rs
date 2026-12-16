use domain::evidence_lineage::LineageReadRequest as Request;
use domain::evidence_lineage::{
    EvidenceKind, LineageDirection, LineageEntry as Entry, LineageStopReason as Reason,
    MAX_LINEAGE_EDGES, MAX_LINEAGE_NODES,
};
use persistence_sqlite::repositories::AdjacencyQuery;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::LineagePageRequest;
use persistence_sqlite::repositories::MAX_LINEAGE_PAGE_BYTES;

use super::{
    cursor::Continuation, cursor::Visit, projection, EvidenceLineageQueryError as Error, Result,
};

pub(super) fn is_entering(state: &Continuation) -> bool {
    state.executions.is_empty() && state.pending.front().is_some_and(|visit| !visit.entered)
}

pub(super) fn step(
    repo: &EvidenceLineageRepo<'_>,
    state: &mut Continuation,
    request: &Request,
) -> Result<bool> {
    if !state.executions.is_empty() {
        execution(repo, state)?;
        return Ok(true);
    }
    let Some(mut visit) = state.pending.pop_front() else {
        return Ok(false);
    };
    if !visit.entered {
        state
            .buffered
            .push_back(projection::node(repo, &visit.reference, visit.depth)?);
        if let Some(identity) = visit.reference.assertion_identity() {
            projection::fact(repo, state, identity, request.include_execution)?;
        } else if request.include_execution && visit.reference.kind() == EvidenceKind::Target {
            projection::execution(state, visit.reference.clone())?;
        }
        visit.entered = true;
        state.pending.push_front(visit);
        return Ok(false);
    }
    adjacent(repo, state, request, visit)?;
    Ok(true)
}

fn execution(repo: &EvidenceLineageRepo<'_>, state: &mut Continuation) -> Result<()> {
    let mut current = state
        .executions
        .pop_front()
        .expect("execution subject exists");
    let page = repo.executions(
        &current.subject,
        &state.snapshot,
        LineagePageRequest {
            limit: 1,
            max_bytes: MAX_LINEAGE_PAGE_BYTES,
            cursor: current.after,
        },
    )?;
    for link in page.items {
        state.buffered.push_back(Entry::Execution { link });
    }
    if let Some(after) = page.next {
        current.after = Some(after);
        state.executions.push_front(current);
    }
    Ok(())
}

fn adjacent(
    repo: &EvidenceLineageRepo<'_>,
    state: &mut Continuation,
    request: &Request,
    mut visit: Visit,
) -> Result<()> {
    let direction = request.direction;
    let mut subject = visit.reference.clone();
    let mut assertion = None;
    if direction == LineageDirection::Reverse {
        if let Some(identity) = visit.reference.assertion_identity() {
            let Some(record) = repo.version(identity.case_id(), identity.version_id())? else {
                return Ok(());
            };
            if record.ledger_sequence > state.snapshot.high_water() {
                return Ok(());
            }
            subject = record.version.definition().subject.clone();
            assertion = Some(identity);
        }
    }
    let page = repo.adjacent(&AdjacencyQuery {
        subject: &subject,
        direction,
        relations: &request.relations,
        snapshot: &state.snapshot,
        page: LineagePageRequest {
            limit: 1,
            max_bytes: MAX_LINEAGE_PAGE_BYTES,
            cursor: visit.after.take(),
        },
    })?;
    for link in page.items {
        if assertion.is_some_and(|identity| &link.assertion != identity) {
            continue;
        }
        let next = match direction {
            LineageDirection::Forward => &link.subject,
            LineageDirection::Reverse => &link.input,
        };
        let id = next
            .canonical_id()
            .map_err(|_| Error::InvalidStoredRecord)?;
        let new_node = !state.nodes.contains(&id);
        if new_node && visit.depth >= request.max_depth {
            state.reasons.insert(Reason::DepthLimit);
            continue;
        }
        if !state.edges.contains(&link.id) && state.edges.len() >= MAX_LINEAGE_EDGES as usize
            || new_node && state.nodes.len() >= MAX_LINEAGE_NODES as usize
        {
            state.reasons.insert(Reason::TraversalLimit);
            state.stopped = true;
            return Ok(());
        }
        if state.edges.insert(link.id.clone()) {
            let record = projection::fact(repo, state, &link.assertion, request.include_execution)?
                .ok_or(Error::InvalidStoredRecord)?;
            state.buffered.push_back(Entry::Support {
                link: super::support::project(&record, &link)?,
            });
        }
        if new_node {
            state.nodes.insert(id);
            state.pending.push_back(Visit {
                reference: next.clone(),
                depth: visit.depth + 1,
                entered: false,
                after: None,
            });
        }
    }
    if let Some(after) = page.next {
        visit.after = Some(after);
        state.pending.push_front(visit);
    }
    Ok(())
}
