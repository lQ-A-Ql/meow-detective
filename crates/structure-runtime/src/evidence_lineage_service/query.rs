use domain::{evidence_lineage::EvidenceRef, structure::canonical_identity_digest};
use persistence_sqlite::repositories::evidence_lineage_repo::EvidenceLineageRepo;
use source_kernel::active_case::ActiveCase;
use transport::dto::evidence_lineage::{EvidenceLineagePageDto, EvidenceLineageRequestDto};

use super::{
    cursor::Continuation, page, projection, EvidenceLineageQueryError as Error,
    EvidenceLineageService, Result,
};

pub(super) fn get(
    service: &EvidenceLineageService,
    active: &ActiveCase,
    request: &EvidenceLineageRequestDto,
) -> Result<EvidenceLineagePageDto> {
    request.validate().map_err(|_| Error::InvalidRequest)?;
    let subject: EvidenceRef =
        serde_json::from_str(&request.subject_json).map_err(|_| Error::InvalidRequest)?;
    if subject.case_id() != active.meta.id.0 {
        return Err(Error::Unavailable);
    }
    let binding = binding(active, request, &subject)?;
    let connection = active.connection().map_err(|_| Error::SessionUnavailable)?;
    if !connection.is_autocommit() {
        return Err(Error::SessionUnavailable);
    }
    let tx = connection.unchecked_transaction()?;
    let repo = EvidenceLineageRepo::new(&tx);
    let mut state = match &request.cursor {
        Some(cursor) => {
            let mut state = service.cursors.load(cursor, &binding)?;
            repo.validate_snapshot(&state.snapshot)?;
            for entry in &mut state.buffered {
                if let transport::dto::evidence_lineage::EvidenceLineageEntryDto::Node {
                    reference_json,
                    depth,
                    ..
                } = entry
                {
                    let reference: EvidenceRef = serde_json::from_str(reference_json)
                        .map_err(|_| Error::InvalidStoredRecord)?;
                    *entry = projection::node(&repo, &reference, *depth)?;
                }
            }
            state
        }
        None => Continuation::new(binding, repo.snapshot(subject.case_id())?, subject.clone())?,
    };
    let mut result = page::read(&repo, request, &subject, &mut state)?;
    tx.commit()?;
    if state.has_more() {
        result.next_cursor = Some(service.cursors.issue(state)?);
    }
    result.validate().map_err(|_| Error::InvalidStoredRecord)?;
    Ok(result)
}

fn binding(
    active: &ActiveCase,
    request: &EvidenceLineageRequestDto,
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
