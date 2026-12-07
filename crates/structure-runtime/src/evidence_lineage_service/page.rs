use domain::evidence_lineage::LineageReadRequest as Request;
use domain::evidence_lineage::{EvidenceRef, LineagePageSizing};
use domain::evidence_lineage::{
    LineageEntry as Entry, LineagePage as Page, LineageStopReason as Reason,
};
use persistence_sqlite::repositories::evidence_lineage_repo::EvidenceLineageRepo;

use super::{
    cursor::Continuation, cursor::TOKEN_BYTES, traversal, EvidenceLineageQueryError as Error,
    Result,
};

pub(super) fn read(
    repo: &EvidenceLineageRepo<'_>,
    request: &Request,
    subject: &EvidenceRef,
    state: &mut Continuation,
    sizing: LineagePageSizing,
) -> Result<Page> {
    let mut entries = Vec::new();
    let mut rows = 0;
    let mut nodes = 0;
    let mut entry_bytes = 0usize;
    state
        .reasons
        .retain(|reason| matches!(reason, Reason::DepthLimit | Reason::TraversalLimit));
    let reserved = response(subject, state, Vec::new(), true);
    loop {
        if let Some(candidate) = state.buffered.pop_front() {
            if matches!(&candidate, Entry::Node { .. }) && nodes == request.max_nodes {
                state.buffered.push_front(candidate);
                state.reasons.insert(Reason::NodeBudget);
                break;
            }
            let candidate_bytes =
                (sizing.entry_bytes)(&candidate).map_err(|_| Error::InvalidStoredRecord)?;
            let candidate_total = entry_bytes
                .checked_add(candidate_bytes)
                .ok_or(Error::PageBudget)?;
            if (sizing.response_bytes)(&reserved, candidate_total)
                .map_err(|_| Error::InvalidStoredRecord)?
                > request.page_bytes as usize
            {
                state.buffered.push_front(candidate);
                if entries.is_empty() {
                    return Err(Error::PageBudget);
                }
                state.reasons.insert(Reason::PageBytes);
                break;
            }
            if matches!(&candidate, Entry::Node { .. }) {
                nodes += 1;
            }
            entries.push(candidate);
            entry_bytes += candidate_bytes;
            if entries.len() == usize::from(request.page_size) && state.has_more() {
                state.reasons.insert(Reason::PageSize);
                break;
            }
            continue;
        }
        if !state.has_more() {
            break;
        }
        if rows == request.max_edges {
            state.reasons.insert(Reason::EdgeBudget);
            break;
        }
        if nodes == request.max_nodes && traversal::is_entering(state) {
            state.reasons.insert(Reason::NodeBudget);
            break;
        }
        rows += u32::from(traversal::step(repo, state, request)?);
    }
    let result = response(subject, state, entries, false);
    if (sizing.response_bytes)(&result, entry_bytes).map_err(|_| Error::InvalidStoredRecord)?
        > request.page_bytes as usize
    {
        return Err(Error::PageBudget);
    }
    Ok(result)
}

fn response(
    subject: &EvidenceRef,
    state: &Continuation,
    entries: Vec<Entry>,
    reserve: bool,
) -> Page {
    let stop_reasons = if reserve {
        vec![
            Reason::PageSize,
            Reason::PageBytes,
            Reason::NodeBudget,
            Reason::EdgeBudget,
            Reason::DepthLimit,
            Reason::TraversalLimit,
        ]
    } else {
        state.reasons.iter().copied().collect()
    };
    Page {
        subject: subject.clone(),
        manifest_sha256: state.snapshot.manifest_sha256().into(),
        high_water: state.snapshot.high_water(),
        entries,
        nodes_visited: if reserve {
            u64::from(domain::evidence_lineage::MAX_LINEAGE_NODES)
        } else {
            state.nodes.len() as u64
        },
        edges_visited: if reserve {
            u64::from(domain::evidence_lineage::MAX_LINEAGE_EDGES)
        } else {
            state.edges.len() as u64
        },
        stop_reasons,
        next_cursor: (reserve || state.has_more()).then(|| "0".repeat(TOKEN_BYTES)),
    }
}
