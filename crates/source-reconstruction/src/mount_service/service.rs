use std::{path::Path, sync::Arc};

use super::{MountServiceError, PreparedPhysicalImageKind};
use domain::{CaseId, DataSourceId};
use evidence_block::{BlockProvider, EvidenceReaderBlockProvider, ReadOnlyScsiDevice};
use evidence_mount::{MountReadPolicy, MountSession};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::CaseReadSession;
use source_kernel::source_runtime::binding_for_scope;
use source_kernel::source_runtime::SourceReadScope;

pub struct MountService<'a> {
    connection: &'a mut CaseReadSession,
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
    pub fn new(connection: &'a mut CaseReadSession, root: &'a Path, case: &'a CaseId) -> Self {
        Self {
            connection,
            root,
            case,
        }
    }

    pub fn logical(
        &mut self,
        source: &DataSourceId,
        partition: usize,
        policy: MountReadPolicy,
    ) -> Result<MountSession, MountServiceError> {
        let root = self.root;
        let case = self.case;
        let (session, scope) = self.connection.with_read_snapshot(|snapshot| {
            let reference = SourceRevisionRepo::new(snapshot)
                .current(&case.0, &source.0)?
                .0;
            let scope =
                evidence_access::source_runtime::media::catalog_scope(snapshot, root, &reference)?;
            let session = super::open::prepare_mount_session(
                snapshot,
                root,
                case,
                source,
                partition,
                policy,
                scope.clone(),
            )?;
            Ok::<_, MountServiceError>((session, scope))
        })?;
        scope.validate_full()?;
        Ok(session)
    }

    pub fn physical(
        &mut self,
        source_id: &DataSourceId,
    ) -> Result<PreparedPhysicalMount, MountServiceError> {
        let root = self.root;
        let case = self.case;
        let prepared = self.connection.with_read_snapshot(|snapshot| {
            let source = DataSourceRepo::new(snapshot)
                .find_by_id(case, source_id)?
                .ok_or_else(|| MountServiceError::NotFound("data source".into()))?;
            if super::prepare_physical_mount_source(snapshot, source_id)?
                == PreparedPhysicalImageKind::MdRaid
            {
                return Err(MountServiceError::Unsupported(
                    "MD RAID logical sources cannot be presented as physical disks".into(),
                ));
            }
            let reference = SourceRevisionRepo::new(snapshot)
                .current(&case.0, &source_id.0)?
                .0;
            let scope =
                evidence_access::source_runtime::media::catalog_scope(snapshot, root, &reference)?;
            let reader = evidence_access::source_runtime::media::open_for_scope(
                snapshot, root, case, &source, &scope,
            )?;
            let provider: Arc<dyn BlockProvider> =
                Arc::new(EvidenceReaderBlockProvider::new(reader));
            Ok::<_, MountServiceError>(PreparedPhysicalMount { provider, scope })
        })?;
        prepared.provider.validate_read_scope()?;
        Ok(prepared)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mount_service/service.rs"]
mod tests;
