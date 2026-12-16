use domain::{
    structure::{NativeObservation, ObservationDetail, ObservationIndex, SourceRevisionRef},
    CaseId,
};

use super::{lvm, ObservationPublication, StructureObservationError};

pub struct PreparedSourceObservations {
    pub(super) case_id: CaseId,
    pub(super) source: SourceRevisionRef,
    pub(super) indexes: Vec<ObservationIndex>,
    pub(super) objects: Vec<lvm::PreparedObjectVersion>,
}

pub fn prepare_source_observations(
    source_conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    publication: &ObservationPublication<'_>,
    observations: &[NativeObservation],
) -> Result<PreparedSourceObservations, StructureObservationError> {
    if publication.acquisition_id.is_empty()
        || publication.attempt_id.is_empty()
        || publication.generation.is_empty()
        || publication.case_id.0 != publication.source.case_id
    {
        return Err(StructureObservationError::InvalidIdentity);
    }
    let mut indexes = Vec::with_capacity(observations.len());
    let mut objects = Vec::new();
    for observation in observations {
        let detail = ObservationDetail {
            details: observation.details.clone(),
        };
        let digest =
            persistence_source::repositories::observation_repo::observation_detail_digest(&detail)?;
        let index = ObservationIndex::new(
            publication.source.clone(),
            observation,
            digest,
            publication.attempt_id.to_owned(),
            publication.generation.to_owned(),
            publication.receipt.to_owned(),
        )?;
        objects.extend(lvm::prepare_observation_objects(
            publication.case_id,
            publication.acquisition_id,
            publication.source,
            &index,
            observation,
        )?);
        persistence_source::repositories::observation_repo::write_observation_detail(
            source_conn,
            &index,
            &detail,
        )?;
        indexes.push(index);
    }
    Ok(PreparedSourceObservations {
        case_id: publication.case_id.clone(),
        source: publication.source.clone(),
        indexes,
        objects,
    })
}
