use std::path::PathBuf;

use persistence_sqlite::repositories as entity_repo;
use persistence_sqlite::CaseReadSession;

use super::model::LoadedEntity;
use crate::entity_resolution::EntityResolutionError;

pub(super) fn load_entities(
    db_paths: &[PathBuf],
) -> Result<Vec<LoadedEntity>, EntityResolutionError> {
    let mut entities = Vec::new();
    for (database_index, path) in db_paths.iter().enumerate() {
        let session = CaseReadSession::open(path).map_err(|error| {
            EntityResolutionError::Other(format!("failed to open {}: {error}", path.display()))
        })?;
        entities.extend(
            entity_repo::resolved_entities(&session)?
                .into_iter()
                .map(|row| LoadedEntity {
                    entity_id: row.entity_id,
                    case_id: row.case_id,
                    entity_type: row.entity_type,
                    canonical_value: row.canonical_value,
                    database_index,
                }),
        );
    }
    entities.sort_by(|left, right| {
        left.database_index
            .cmp(&right.database_index)
            .then_with(|| left.case_id.cmp(&right.case_id))
            .then_with(|| left.entity_id.cmp(&right.entity_id))
    });
    Ok(entities)
}
