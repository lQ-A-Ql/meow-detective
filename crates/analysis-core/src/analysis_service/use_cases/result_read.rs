use domain::{
    evidence_lineage::{GenerationRef, ReceiptKind, ReceiptRef},
    query_page::{ResultOrigin, ResultPublication},
    CaseId, DataSourceId, DataSourcePlatform,
};
use persistence_source::{
    analysis_results::{read_analysis_result, AnalysisResultError},
    repositories::artifact_repo::ArtifactRepo,
    runtime::{ReadOnlySourceStorageHandle, StorageRuntimeError},
    store::SourceReadSnapshot,
};
use persistence_source::{SourceReadAccess, SourceReadSession, SourceReadView};
use persistence_sqlite::repositories::source_capability_repo::SourceCapabilityRepo;
use persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo;
use persistence_sqlite::CaseReadAccess;
use std::{io, path::Path};

use super::source::open_ready_analysis_source_read_only;
use crate::analysis_service::{
    extraction::confirmed_result, validate_analysis_categories, AnalysisQuerySource,
    AnalysisServiceError,
};

pub(crate) struct AnalysisResultRead {
    pub(crate) connection: SourceReadSession,
    pub(crate) platform: DataSourcePlatform,
    pub(crate) handle: ReadOnlySourceStorageHandle,
    pub(crate) scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    pub(crate) snapshot: SourceReadSnapshot,
    receipt: ReceiptRef,
    record_generation: GenerationRef,
    origin: ResultOrigin,
}

impl AnalysisResultRead {
    pub(crate) fn open(
        case_conn: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        case_id: &CaseId,
        data_source_id: &DataSourceId,
        receipt: &ReceiptRef,
        capability: &str,
    ) -> Result<Self, AnalysisServiceError> {
        Self::open_for_capabilities(
            case_conn,
            case_root,
            case_id,
            data_source_id,
            receipt,
            &[capability],
        )
    }

    pub(crate) fn open_for_capabilities(
        case_conn: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        case_id: &CaseId,
        data_source_id: &DataSourceId,
        receipt: &ReceiptRef,
        capabilities: &[&str],
    ) -> Result<Self, AnalysisServiceError> {
        if receipt.kind() != ReceiptKind::SnapshotAnalysis {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis result receipt kind is invalid".into(),
            ));
        }
        let source = receipt.generation().source_revision();
        if source.case_id != case_id.0 || source.source_id != data_source_id.0 {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis result receipt belongs to another source".into(),
            ));
        }
        let confirmed = StructureReceiptRepo::new(case_conn)
            .confirmed_snapshot(&case_id.0, receipt.id())
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))?
            .ok_or_else(|| {
                AnalysisServiceError::InvalidInput(
                    "analysis result receipt is not confirmed".into(),
                )
            })?;
        if ReceiptRef::from_snapshot(&confirmed)
            .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?
            != *receipt
        {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis result receipt identity changed".into(),
            ));
        }
        let result = read_analysis_result(case_root, source, receipt.id()).map_err(|error| {
            let retired = match &error {
                AnalysisResultError::Runtime(
                    StorageRuntimeError::MissingRoot(_) | StorageRuntimeError::InvalidRoot(_),
                )
                | AnalysisResultError::GenerationRetired => true,
                AnalysisResultError::Io(error) => error.kind() == std::io::ErrorKind::NotFound,
                _ => false,
            };
            if retired {
                AnalysisServiceError::ResultRetired
            } else {
                AnalysisServiceError::InvalidInput(error.to_string())
            }
        })?;
        let manifest = confirmed_result::parse(&result)
            .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?;
        let analysis_source =
            open_ready_analysis_source_read_only(case_conn, case_root, case_id, data_source_id)?;
        validate_analysis_categories(analysis_source.platform, capabilities)?;
        Self::from_generation(analysis_source, case_root, receipt, &confirmed, manifest)
    }

    fn from_generation(
        analysis_source: super::source::AnalysisSource<SourceReadSession>,
        case_root: &Path,
        receipt: &ReceiptRef,
        confirmed: &domain::structure::SnapshotAnalysisReceipt,
        manifest: confirmed_result::ResultManifest,
    ) -> Result<Self, AnalysisServiceError> {
        let source = receipt.generation().source_revision();
        let handle = persistence_source::runtime::open_source_generation_read_only(
            case_root,
            &source.source_id,
            &manifest.generation,
        )
        .map_err(|error| match error {
            StorageRuntimeError::MissingRoot(_)
            | StorageRuntimeError::InvalidRoot(_)
            | StorageRuntimeError::SourceClosing(_) => AnalysisServiceError::ResultRetired,
            error => AnalysisServiceError::Other(error.to_string()),
        })?;
        let scope = source_kernel::source_runtime::read_scope::SourceReadScope::acquire_published_generation(
            case_root,
            source,
            &confirmed.dependency_revisions,
            &manifest.generation,
            &confirmed.generation_identity,
        )
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
        let connection = scope.open_control_reader()?;
        let snapshot = handle.snapshot();
        let storage_generation = manifest.generation;
        let record_revision = handle
            .artifact_cursor_revision(&snapshot)
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
        if record_revision != manifest.artifact_revision {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis result records changed after confirmation".into(),
            ));
        }
        let record_generation = GenerationRef::new(
            source.clone(),
            domain::structure::canonical_identity(
                "source-query-generation-v1",
                &(&storage_generation, "artifacts", record_revision),
            )
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))?,
        )
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
        Ok(Self {
            connection,
            platform: analysis_source.platform,
            handle,
            scope,
            snapshot,
            receipt: receipt.clone(),
            record_generation,
            origin: ResultOrigin {
                storage_generation,
                record_revision,
                publication: ResultPublication::Confirmed,
            },
        })
    }

    pub(crate) fn generation(&self) -> io::Result<domain::evidence_lineage::GenerationRef> {
        domain::evidence_lineage::GenerationRef::new(
            self.scope.source().clone(),
            self.scope.generation_identity(),
        )
        .map_err(io::Error::other)
    }

    pub(crate) fn catalog_scope(
        &self,
        case_conn: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
    ) -> Result<source_kernel::source_runtime::read_scope::SourceReadScope, AnalysisServiceError>
    {
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
            .require_current(self.scope.source())
            .map_err(|error| match error {
                persistence_sqlite::DbError::SourceRevisionChanged => {
                    AnalysisServiceError::ResultRetired
                }
                error => error.into(),
            })?;
        let name = persistence_source::control::generation::generation_name(&self.connection)?;
        let handle = persistence_source::runtime::open_source_generation_read_only(
            case_root,
            &self.scope.source().source_id,
            &name,
        )
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
        let catalog = source_kernel::source_runtime::read_scope::catalog_generation(
            self.scope.source(),
            &handle,
        )?;
        if catalog.generation() != self.scope.generation_identity() {
            return Err(AnalysisServiceError::ResultRetired);
        }
        let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
            case_conn,
            case_root,
            self.scope.source(),
        )?;
        if scope.generation_identity() != catalog.generation() {
            return Err(AnalysisServiceError::ResultRetired);
        }
        Ok(scope)
    }
}

impl AnalysisQuerySource for AnalysisResultRead {
    fn result(&self) -> Option<ReceiptRef> {
        Some(self.receipt.clone())
    }

    fn record_identity(
        &self,
        artifact: &str,
    ) -> Result<Option<domain::analysis_query::AnalysisRecordIdentityDto>, AnalysisServiceError>
    {
        Ok(Some(domain::analysis_query::AnalysisRecordIdentityDto {
            evidence_ref: domain::evidence_lineage::EvidenceRef::artifact(
                self.record_generation.clone(),
                domain::ArtifactId(artifact.into()),
            )
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))?,
            origin: self.origin.clone(),
        }))
    }

    fn connection(&self) -> SourceReadView<'_> {
        self.connection.read()
    }

    fn artifacts(&self) -> ArtifactRepo<'_> {
        ArtifactRepo::from_snapshot(&self.connection, &self.handle, &self.snapshot)
    }

    fn read_summary_cache(&self, key: &[u8]) -> Result<Option<Vec<u8>>, AnalysisServiceError> {
        persistence_source::store::meta::read_summary_cache_raw(
            &self.handle.read_handle(),
            &self.snapshot,
            key,
        )
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))
    }
}

pub fn current_artifacts_receipt(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<ReceiptRef, AnalysisServiceError> {
    let row = SourceCapabilityRepo::new(case_conn)
        .get(&case_id.0, &data_source_id.0, "artifacts")?
        .filter(|row| matches!(row.state.as_str(), "ready" | "partial") && row.derived == 0)
        .ok_or(AnalysisServiceError::ResultRetired)?;
    let receipt_id = row
        .result_receipt_id
        .as_deref()
        .ok_or(AnalysisServiceError::ResultRetired)?;
    let receipt = StructureReceiptRepo::new(case_conn)
        .confirmed_snapshot(&case_id.0, receipt_id)
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?
        .ok_or(AnalysisServiceError::ResultRetired)?;
    if !row.matches_receipt(&receipt) {
        return Err(AnalysisServiceError::InvalidInput(
            "analysis result receipt does not match its capability".into(),
        ));
    }
    ReceiptRef::from_snapshot(&receipt)
        .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))
}
