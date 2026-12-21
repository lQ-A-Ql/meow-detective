use domain::evidence_lineage::{EvidenceKind, EvidenceRef};
use rusqlite::{params, Transaction};

use super::{LineageRepoError, LineageRepoResult};

pub(super) fn project(tx: &Transaction<'_>, subject: &EvidenceRef) -> LineageRepoResult<u64> {
    let kind = match subject.kind() {
        EvidenceKind::Artifact => "artifact",
        EvidenceKind::Timeline => "timeline_event",
        _ => return Ok(0),
    };
    let id = subject
        .local_id()
        .ok_or(LineageRepoError::Binding("analysis object"))?;
    let source = subject
        .source()
        .ok_or(LineageRepoError::Binding("analysis source"))?;
    let environment_id = format!("source:{}@{}", source.source_id, source.revision);
    let environments = ensure_environment(tx, source, &environment_id)?;
    let links = tx.prepare_cached(
        "INSERT INTO analysis_object_links(analysis_object_id,analysis_kind,environment_object_id,
            storage_object_id,evidence_source_id,relation_kind,provenance_assertion_id)
         SELECT ?1,?2,?3,NULL,?4,'observed_on',NULL WHERE NOT EXISTS(
            SELECT 1 FROM analysis_object_links WHERE analysis_object_id=?1 AND analysis_kind=?2
                AND environment_object_id=?3 AND evidence_source_id=?4 AND relation_kind='observed_on')",
    )?.execute(params![id,kind,environment_id,source.source_id])?;
    Ok((environments + links) as u64)
}

pub(super) fn ensure_environment(
    tx: &Transaction<'_>,
    source: &domain::structure::SourceRevisionRef,
    environment_id: &str,
) -> LineageRepoResult<usize> {
    Ok(tx.prepare_cached(
        "INSERT INTO environment_objects(id,case_id,object_kind,name,identity_state,status,provenance_json)
         SELECT ?1,case_id,'os_instance',name,'candidate','ready',?3 FROM data_sources WHERE id=?2 AND case_id=?4
         ON CONFLICT(id) DO NOTHING",
    )?.execute(params![environment_id,source.source_id,
            serde_json::json!({"dataSourceId":source.source_id,"sourceRevision":source,
                "projection":"source_revision_index"}).to_string(),source.case_id])?)
}
