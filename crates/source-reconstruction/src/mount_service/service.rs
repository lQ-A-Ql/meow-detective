use std::{path::Path, sync::Arc};

use domain::{structure::SourceRevisionRef, CaseId, DataSourceId};
use evidence_block::{BlockProvider, EvidenceReaderBlockProvider, ReadOnlyScsiDevice};
use evidence_mount::{MountReadPolicy, MountSession};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use rusqlite::Connection;
use source_kernel::source_runtime::read_scope::SourceReadScope;

use super::{MountServiceError, PreparedPhysicalImageKind};

pub struct MountService<'a> {
    connection: &'a Connection,
    root: &'a Path,
    case: &'a CaseId,
}

pub struct PreparedPhysicalMount {
    provider: Arc<dyn BlockProvider>,
}

impl PreparedPhysicalMount {
    pub fn into_device(self) -> Result<ReadOnlyScsiDevice, MountServiceError> {
        Ok(ReadOnlyScsiDevice::from_provider(self.provider)?)
    }
}

impl<'a> MountService<'a> {
    pub fn new(connection: &'a Connection, root: &'a Path, case: &'a CaseId) -> Self {
        Self {
            connection,
            root,
            case,
        }
    }

    pub fn logical(
        &self,
        source: &DataSourceId,
        partition: usize,
        policy: MountReadPolicy,
    ) -> Result<MountSession, MountServiceError> {
        let reference = SourceRevisionRepo::new(self.connection)
            .current(&self.case.0, &source.0)?
            .0;
        let scope = catalog_scope(self.connection, self.root, &reference)?;
        super::open::prepare_mount_session(
            self.connection,
            self.root,
            self.case,
            source,
            partition,
            policy,
            scope,
        )
    }

    pub fn physical(
        &self,
        source_id: &DataSourceId,
    ) -> Result<PreparedPhysicalMount, MountServiceError> {
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(persistence_sqlite::DbError::from)?;
        let source = DataSourceRepo::new(&transaction)
            .find_by_id(self.case, source_id)?
            .ok_or_else(|| MountServiceError::NotFound("data source".into()))?;
        let prepared = super::prepare_physical_mount_source(&transaction, source_id)?;
        if prepared.image_kind == PreparedPhysicalImageKind::MdRaid {
            return Err(MountServiceError::Unsupported(
                "MD RAID logical sources cannot be presented as physical disks".into(),
            ));
        }
        let reference = SourceRevisionRepo::new(&transaction)
            .current(&self.case.0, &source_id.0)?
            .0;
        let reader = super::emulation_media_reader::open(
            &transaction,
            self.root,
            self.case,
            &source,
            &reference,
        )?;
        let provider = Arc::new(EvidenceReaderBlockProvider::new(reader));
        transaction
            .commit()
            .map_err(persistence_sqlite::DbError::from)?;
        provider.validate_read_scope()?;
        Ok(PreparedPhysicalMount { provider })
    }
}

pub(super) fn catalog_scope(
    conn: &Connection,
    root: &Path,
    reference: &SourceRevisionRef,
) -> Result<SourceReadScope, MountServiceError> {
    let kind = DataSourceRepo::new(conn).source_kind(&DataSourceId(reference.source_id.clone()))?;
    if matches!(
        kind,
        domain::DataSourceKind::Raw | domain::DataSourceKind::E01
    ) {
        let scope = SourceReadScope::acquire(root, reference)?;
        let (content, _permit) = evidence_access::source_runtime::content::load_registered_content(
            conn, root, reference,
        )?;
        let paths = content
            .snapshot
            .paths()
            .map(Path::to_path_buf)
            .collect::<Vec<_>>();
        let scope = scope.with_backing_files(&paths)?;
        content.snapshot.validate()?;
        return Ok(scope);
    }
    super::emulation_media::media_source_scope(conn, root, reference)
}

#[cfg(test)]
#[path = "../../tests/unit/mount_service/service.rs"]
mod tests;
