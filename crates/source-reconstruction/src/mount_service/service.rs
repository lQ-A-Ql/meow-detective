use std::{path::Path, sync::Arc};

use super::{MountServiceError, PreparedPhysicalImageKind};
use domain::{structure::SourceRevisionRef, CaseId, DataSourceId};
use evidence_block::{BlockProvider, EvidenceReaderBlockProvider, ReadOnlyScsiDevice};
use evidence_mount::{MountReadPolicy, MountSession};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use rusqlite::Connection;
use source_kernel::source_runtime::read_scope::{binding_for_scope, SourceReadScope};

pub struct MountService<'a> {
    connection: &'a Connection,
    root: &'a Path,
    case: &'a CaseId,
}

pub struct PreparedPhysicalMount {
    provider: Arc<dyn BlockProvider>,
    scope: SourceReadScope,
}

impl PreparedPhysicalMount {
    pub fn device(&self) -> Result<ReadOnlyScsiDevice, MountServiceError> {
        self.validate()?;
        Ok(ReadOnlyScsiDevice::from_provider(self.provider.clone())?)
    }

    pub fn binding(&self) -> domain::structure::SourceBinding {
        binding_for_scope(&self.scope)
    }

    pub fn validate(&self) -> Result<(), MountServiceError> {
        self.scope.validate_full().map_err(Into::into)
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
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(persistence_sqlite::DbError::from)?;
        let reference = SourceRevisionRepo::new(&transaction)
            .current(&self.case.0, &source.0)?
            .0;
        let scope = catalog_scope(&transaction, self.root, &reference)?;
        let session = super::open::prepare_mount_session(
            &transaction,
            self.root,
            self.case,
            source,
            partition,
            policy,
            scope.clone(),
        )?;
        transaction
            .commit()
            .map_err(persistence_sqlite::DbError::from)?;
        scope.validate_full()?;
        Ok(session)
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
        if prepared == PreparedPhysicalImageKind::MdRaid {
            return Err(MountServiceError::Unsupported(
                "MD RAID logical sources cannot be presented as physical disks".into(),
            ));
        }
        let reference = SourceRevisionRepo::new(&transaction)
            .current(&self.case.0, &source_id.0)?
            .0;
        let scope = catalog_scope(&transaction, self.root, &reference)?;
        let reader = super::emulation_media_reader::open_for_scope(
            &transaction,
            self.root,
            self.case,
            &source,
            &scope,
        )?;
        let provider = Arc::new(EvidenceReaderBlockProvider::new(reader));
        transaction
            .commit()
            .map_err(persistence_sqlite::DbError::from)?;
        provider.validate_read_scope()?;
        Ok(PreparedPhysicalMount { provider, scope })
    }
}

pub(super) fn catalog_scope(
    conn: &Connection,
    root: &Path,
    reference: &SourceRevisionRef,
) -> Result<source_kernel::source_runtime::read_scope::SourceReadScope, MountServiceError> {
    let kind = DataSourceRepo::new(conn).source_kind(&DataSourceId(reference.source_id.clone()))?;
    if matches!(
        kind,
        domain::DataSourceKind::Raw | domain::DataSourceKind::E01
    ) {
        return Ok(
            evidence_access::source_runtime::content::acquire_catalog_scope(conn, root, reference)?,
        );
    }
    super::emulation_media::media_source_scope(conn, root, reference)
}

#[cfg(test)]
#[path = "../../tests/unit/mount_service/service.rs"]
mod tests;
