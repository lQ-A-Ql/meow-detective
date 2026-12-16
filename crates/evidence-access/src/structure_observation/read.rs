use domain::{
    structure::{NativeObservation, SourceRevisionRef},
    DataSourceId,
};
use persistence_sqlite::repositories::structure_observation_repo::StructureObservationRepo;
use persistence_sqlite::CaseReadAccess;

use super::StructureObservationError;

pub fn read_source_observations(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    source: &SourceRevisionRef,
) -> Result<Vec<NativeObservation>, StructureObservationError> {
    let indexes = StructureObservationRepo::new(case_conn).list_published(source)?;
    if indexes.is_empty() {
        return Ok(Vec::new());
    }
    let source_conn = persistence_source::control::open_registered_source_db_read_only(
        case_conn,
        case_root,
        &DataSourceId(source.source_id.clone()),
    )?;
    let store = persistence_source::runtime::open_store(&source_conn)?
        .ok_or(StructureObservationError::InvalidGeneration)?;
    let manifest = persistence_source::store::read_source_generation_manifest_at_path(
        store.path(),
        &source.source_id,
    )?;
    let generation = persistence_source::control::generation::generation_name(&source_conn)?;
    let mut observations = Vec::with_capacity(indexes.len());
    for index in indexes {
        if index.generation != generation
            || index.attempt_id != manifest.attempt_id
            || index.receipt != manifest.projection_batch_digest
        {
            return Err(StructureObservationError::InvalidGeneration);
        }
        let detail = persistence_source::repositories::observation_repo::read_observation_detail(
            &source_conn,
            &index,
        )?;
        observations.push(NativeObservation {
            native_identity: index.native_identity,
            version: index.version,
            location: index.location,
            parser_version: index.parser_version,
            native_checksum_verified: index.native_checksum_verified,
            details: detail.details,
        });
    }
    Ok(observations)
}
