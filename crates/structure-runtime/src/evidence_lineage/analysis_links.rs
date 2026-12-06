use domain::evidence_lineage::EvidenceKind;
use rusqlite::{params, Transaction};

use super::{pages::PreparedFact, LineagePublicationError, LineagePublicationResult};

pub(super) fn project(tx: &Transaction<'_>, fact: &PreparedFact) -> LineagePublicationResult<()> {
    let definition = fact.version.definition();
    let kind = match definition.subject.kind() {
        EvidenceKind::Artifact => "artifact",
        EvidenceKind::Timeline => "timeline_event",
        _ => return Ok(()),
    };
    let id = definition
        .subject
        .local_id()
        .ok_or(LineagePublicationError::Binding)?;
    let source = definition
        .subject
        .source()
        .ok_or(LineagePublicationError::Binding)?;
    let environment_id = format!("source:{}@{}", source.source_id, source.revision);
    tx.execute(
        "INSERT INTO environment_objects(id,case_id,object_kind,name,identity_state,status,provenance_json)
         SELECT ?1,case_id,'os_instance',name,'candidate','ready',?3 FROM data_sources WHERE id=?2
         ON CONFLICT(id) DO NOTHING",
        params![environment_id,source.source_id,
            serde_json::json!({"dataSourceId":source.source_id,"sourceRevision":source,
                "projection":"source_revision_index"}).to_string()],
    ).map_err(persistence_sqlite::DbError::from)?;
    tx.execute(
        "INSERT INTO analysis_object_links(analysis_object_id,analysis_kind,environment_object_id,
            storage_object_id,evidence_source_id,relation_kind,provenance_assertion_id)
         SELECT ?1,?2,?3,NULL,?4,'observed_on',NULL WHERE NOT EXISTS(
            SELECT 1 FROM analysis_object_links WHERE analysis_object_id=?1 AND analysis_kind=?2
                AND environment_object_id=?3 AND evidence_source_id=?4 AND relation_kind='observed_on')",
        params![id,kind,environment_id,source.source_id],
    ).map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}
