use std::path::Path;

use domain::{CaseId, DataSource, DataSourceId, DataSourceKind};
use persistence_sqlite::repositories::CatalogPublicationRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

use persistence_sqlite::{CaseReadAccess, CaseReadView};

use super::{
    verify_publication, CatalogProjection, StructurePublicationError, StructurePublicationValidator,
};

struct RegisteredInputs;

impl StructurePublicationValidator for RegisteredInputs {
    fn validate(
        &self,
        conn: CaseReadView<'_>,
        case_id: &CaseId,
        source: &DataSource,
        _fingerprint: &str,
    ) -> Result<(), StructurePublicationError> {
        SourceRevisionRepo::new(&conn).require_current_inputs(&case_id.0, &source.id.0)?;
        Ok(())
    }
}

impl CatalogProjection {
    pub fn for_kind(kind: &DataSourceKind) -> Option<Self> {
        match kind {
            DataSourceKind::CephFs | DataSourceKind::BtrfsPool => Some(Self::SourceOnly),
            DataSourceKind::CephRbd | DataSourceKind::MdRaid | DataSourceKind::LvmLogicalVolume => {
                Some(Self::Partition)
            }
            _ => None,
        }
    }
}

pub fn verify_registered_catalog(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
) -> Result<(), StructurePublicationError> {
    let source = DataSourceRepo::new(conn)
        .find_by_id(case_id, source_id)?
        .ok_or(StructurePublicationError::InvalidPublication)?;
    let Some(projection) = CatalogProjection::for_kind(&source.kind) else {
        return Ok(());
    };
    let publication = CatalogPublicationRepo::new(conn)
        .find(source_id)?
        .ok_or(StructurePublicationError::InvalidPublication)?;
    verify_publication(
        conn,
        case_root,
        &source,
        &publication.input_fingerprint,
        case_id,
        projection,
        &RegisteredInputs,
    )
}
