use super::RegistryBrowserError;
use domain::{CaseId, DataSourceId, FileEntry};
use evidence_access::{
    bitlocker_runtime::BitLockerUnlockRegistry, file_service::PreviewRuntimeRegistry,
};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use source_kernel::source_db;
use std::{path::Path, sync::Arc};

pub struct RegistryBrowserContext<'a> {
    pub case_conn: persistence_sqlite::CaseReadView<'a>,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
    pub bitlocker: &'a Arc<BitLockerUnlockRegistry>,
    pub preview: &'a PreviewRuntimeRegistry,
}
impl RegistryBrowserContext<'_> {
    pub(super) fn validate_source(&self, id: &DataSourceId) -> Result<(), RegistryBrowserError> {
        let platform = source_db::resolve_ready_source_platform(&self.case_conn, self.case_id, id)
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
        if platform != domain::DataSourcePlatform::Windows {
            return Err(RegistryBrowserError::InvalidRequest);
        }
        Ok(())
    }
    pub(super) fn source(
        &self,
        id: &DataSourceId,
    ) -> Result<persistence_source::SourceReadSession, RegistryBrowserError> {
        let source = source_db::open_ready_source_read_only_by_id(
            &self.case_conn,
            self.case_root,
            self.case_id,
            id,
        )
        .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
        if source.platform != domain::DataSourcePlatform::Windows {
            return Err(RegistryBrowserError::InvalidRequest);
        }
        Ok(source.connection)
    }
    pub(super) fn validate_revision(
        &self,
        source: &domain::structure::SourceRevisionRef,
    ) -> Result<(), RegistryBrowserError> {
        if source.case_id != self.case_id.0 {
            return Err(RegistryBrowserError::InvalidRequest);
        }
        let current = SourceRevisionRepo::new(&self.case_conn)
            .current(&source.case_id, &source.source_id)
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?
            .0;
        if current != *source {
            return Err(RegistryBrowserError::ExpiredSession);
        }
        Ok(())
    }
    pub(super) fn fingerprint(
        &self,
        scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
    ) -> Result<String, RegistryBrowserError> {
        let generation = self
            .preview
            .source_generation(&self.case_id.0, &scope.source().source_id)
            .map_err(|_| RegistryBrowserError::ExpiredSession)?;
        domain::structure::canonical_identity_digest(
            "registry-browser-input-v1",
            &(scope.fingerprint(), scope.generation_identity(), generation),
        )
        .map_err(|_| RegistryBrowserError::Internal)
    }
    pub(super) fn file(
        &self,
        conn: &(impl persistence_source::SourceReadAccess + ?Sized),
        id: &domain::FileEntryId,
    ) -> Result<FileEntry, RegistryBrowserError> {
        FileRepo::new(conn)
            .find_by_id(id)
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?
            .ok_or(RegistryBrowserError::SourceUnavailable)
    }
}
