use domain::evidence_lineage::EvidenceRef;
use domain::evidence_lineage::LineageReadRequest as Request;
use persistence_sqlite::repositories::evidence_lineage_repo::EvidenceLineageRepo;
use transport::dto::evidence_lineage::{
    EvidenceLineageEntryDto as Entry, EvidenceLineagePageDto as Page,
    EvidenceLineageStopReasonDto as Reason,
};

use super::{
    cursor::Continuation, cursor::TOKEN_BYTES, projection, traversal,
    EvidenceLineageQueryError as Error, Result,
};

pub(super) fn read(
    repo: &EvidenceLineageRepo<'_>,
    request: &Request,
    subject: &EvidenceRef,
    state: &mut Continuation,
) -> Result<Page> {
    let mut entries = Vec::new();
    let mut rows = 0;
    let mut nodes = 0;
    let mut entry_bytes = 0usize;
    state
        .reasons
        .retain(|reason| matches!(reason, Reason::DepthLimit | Reason::TraversalLimit));
    let envelope_bytes = serde_json::to_vec(&response(subject, state, Vec::new(), true)?)
        .map_err(|_| Error::InvalidStoredRecord)?
        .len();
    loop {
        if let Some(candidate) = state.buffered.pop_front() {
            if matches!(&candidate, Entry::Node { .. }) && nodes == request.max_nodes {
                state.buffered.push_front(candidate);
                state.reasons.insert(Reason::NodeBudget);
                break;
            }
            let candidate_bytes = serde_json::to_vec(&candidate)
                .map_err(|_| Error::InvalidStoredRecord)?
                .len();
            if envelope_bytes + entry_bytes + candidate_bytes + entries.len()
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
    let result = response(subject, state, entries, false)?;
    if result.entries.is_empty()
        && serde_json::to_vec(&result)
            .map_err(|_| Error::InvalidStoredRecord)?
            .len()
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
) -> Result<Page> {
    // Reserve the final reason/cursor envelope while admitting an entry, so JSON
    // escaping and a newly encountered page boundary cannot exceed pageBytes.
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
    Ok(Page {
        subject_json: projection::json(subject)?,
        manifest_sha256: state.snapshot.manifest_sha256().into(),
        high_water: state.snapshot.high_water().to_string(),
        entries,
        nodes_visited: if reserve {
            domain::evidence_lineage::MAX_LINEAGE_NODES.to_string()
        } else {
            state.nodes.len().to_string()
        },
        edges_visited: if reserve {
            domain::evidence_lineage::MAX_LINEAGE_EDGES.to_string()
        } else {
            state.edges.len().to_string()
        },
        stop_reasons,
        next_cursor: (reserve || state.has_more()).then(|| "0".repeat(TOKEN_BYTES)),
    })
}
