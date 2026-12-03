use persistence_sqlite::DbError;
use rusqlite::{params, Transaction};
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::super::{LineagePublicationError, LineagePublicationResult};

pub(super) fn source_index(
    transaction: &Transaction<'_>,
    facts: &SourceTopologyFacts,
    version_id: &str,
) -> LineagePublicationResult<()> {
    let source = &facts.capture.source;
    let provenance = serde_json::json!({
        "dataSourceId":source.source_id,
        "sourceRevision":source,
        "projection":"source_revision_index",
        "assertionVersionId":version_id,
    })
    .to_string();
    let changed = transaction
        .execute(
            "INSERT INTO environment_objects (
            id,case_id,object_kind,name,identity_state,status,provenance_json
         ) SELECT ?1,case_id,'os_instance',name,'candidate','ready',?4
           FROM data_sources WHERE id=?2 AND case_id=?3
         ON CONFLICT(id) DO UPDATE SET name=excluded.name,
            provenance_json=excluded.provenance_json
         WHERE environment_objects.case_id=excluded.case_id
            AND environment_objects.object_kind=excluded.object_kind",
            params![
                format!("source:{}@{}", source.source_id, source.revision),
                source.source_id,
                source.case_id,
                provenance,
            ],
        )
        .map_err(DbError::from)?;
    if changed != 1 {
        return Err(LineagePublicationError::Binding);
    }
    Ok(())
}
