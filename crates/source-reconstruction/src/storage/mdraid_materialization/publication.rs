use std::path::Path;

use domain::{CaseId, DataSource};
use evidence_access::storage_pools::mdraid_array_fingerprint;
use evidence_access::storage_pools::MdRaidPlanError;

use persistence_source::publication as structure_publication;
use persistence_source::publication::CatalogProjection;
use persistence_source::publication::StructurePublicationError;
use persistence_source::publication::StructurePublicationValidator;

pub(super) struct MdRaidValidator;

impl StructurePublicationValidator for MdRaidValidator {
    fn validate(
        &self,
        conn: persistence_sqlite::CaseReadView<'_>,
        case_id: &CaseId,
        source: &DataSource,
        fingerprint: &str,
    ) -> Result<(), StructurePublicationError> {
        super::inputs::validate(&conn, source).map_err(map_error)?;
        let plan = evidence_access::storage_pools::read_mdraid_descriptor(&source.source_path)
            .map_err(map_error)?;
        if mdraid_array_fingerprint(&plan).map_err(map_error)? != fingerprint {
            return Err(StructurePublicationError::InvalidPublication);
        }
        super::object_version::validate(&conn, &case_id.0, &source.id.0, fingerprint)
            .map_err(map_error)?;
        Ok(())
    }
}

pub(super) fn verify_publication(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    source: &DataSource,
    fingerprint: &str,
) -> Result<(), MdRaidPlanError> {
    let case_id =
        persistence_sqlite::repositories::DataSourceRepo::new(&conn).case_id(&source.id)?;
    let validator = MdRaidValidator;
    structure_publication::verify_publication(
        conn,
        case_root,
        source,
        fingerprint,
        &case_id,
        CatalogProjection::Partition,
        &validator,
    )
    .map_err(map_publication_error)
}

fn map_error(error: MdRaidPlanError) -> StructurePublicationError {
    match error {
        MdRaidPlanError::Database(error) => StructurePublicationError::Database(error),
        MdRaidPlanError::Storage(error) => StructurePublicationError::Storage(error),
        MdRaidPlanError::Generation(error) => StructurePublicationError::Generation(error),
        MdRaidPlanError::Io(error) => StructurePublicationError::Io(error),
        MdRaidPlanError::Cancelled => StructurePublicationError::Cancelled,
        other => StructurePublicationError::Validation(other.to_string()),
    }
}

pub(super) fn map_publication_error(error: StructurePublicationError) -> MdRaidPlanError {
    match error {
        StructurePublicationError::Database(error) => MdRaidPlanError::Database(error),
        StructurePublicationError::Storage(error) => MdRaidPlanError::Storage(error),
        StructurePublicationError::Generation(error) => MdRaidPlanError::Generation(error),
        StructurePublicationError::Io(error) => MdRaidPlanError::Io(error),
        StructurePublicationError::InvalidPublication
        | StructurePublicationError::Validation(_) => MdRaidPlanError::InvalidPublication,
        StructurePublicationError::Cancelled => MdRaidPlanError::Cancelled,
    }
}
