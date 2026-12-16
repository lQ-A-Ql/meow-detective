use domain::evidence_lineage::{LineageEntry, LineagePage, LineagePageSizing, LineageReadRequest};
use domain::{evidence_lineage::EvidenceRef, structure::canonical_identity_digest};
use persistence_sqlite::repositories::evidence_lineage_repo::EvidenceLineageRepo;
use source_kernel::active_case::ActiveCase;

use super::{
    cursor::Continuation, page, projection, EvidenceLineageQueryError as Error,
    EvidenceLineageService, Result,
};

pub(super) fn get(
    service: &EvidenceLineageService,
    active: &ActiveCase,
    request: &LineageReadRequest,
    sizing: LineagePageSizing,
) -> Result<LineagePage> {
    request.validate().map_err(|_| Error::InvalidRequest)?;
    let subject = &request.subject;
    if subject.case_id() != active.meta.id.0 {
        return Err(Error::Unavailable);
    }
    let binding = binding(active, request, subject)?;
    let mut connection = persistence_sqlite::CaseReadSession::open(&active.db_path())?;
    let (mut result, state) = connection.with_read_snapshot(|tx| {
        let repo = EvidenceLineageRepo::new(tx);
        let mut state = match &request.cursor {
            Some(cursor) => {
                let mut state = service.cursors.load(cursor, &binding)?;
                repo.validate_snapshot(&state.snapshot)?;
                for entry in &mut state.buffered {
                    if let LineageEntry::Node {
                        reference, depth, ..
                    } = entry
                    {
                        *entry = projection::node(&repo, reference, *depth)?;
                    }
                }
                state
            }
            None => Continuation::new(binding, repo.snapshot(subject.case_id())?, subject.clone())?,
        };
        let result = page::read(&repo, request, subject, &mut state, sizing)?;
        Ok::<_, Error>((result, state))
    })?;
    if state.has_more() {
        result.next_cursor = Some(service.cursors.issue(state)?);
    }
    Ok(result)
}

fn binding(
    active: &ActiveCase,
    request: &LineageReadRequest,
    subject: &EvidenceRef,
) -> Result<String> {
    let mut relations = request.relations.clone();
    relations.sort();
    canonical_identity_digest(
        "evidence-lineage-service-query-v1",
        &(
            &active.meta.id.0,
            &active.session_id,
            subject,
            request.direction,
            relations,
            request.max_depth,
            request.max_nodes,
            request.max_edges,
            request.page_size,
            request.page_bytes,
            request.include_execution,
        ),
    )
    .map_err(|_| Error::InvalidRequest)
}
