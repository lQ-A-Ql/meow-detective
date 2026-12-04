use std::collections::BTreeSet;

use domain::structure::{
    AcquisitionId, NamespaceOrdering, NamespaceQuery, SourceCaptureRef, SourceRevisionContent,
    SourceRevisionRef,
};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    storage_control_repo::{StorageControlRepo, StorageOperationState},
    structure_lifecycle_repo::StructureLifecycleRepo,
};
use source_kernel::source_runtime::namespace_snapshot::{
    FileNamespaceSnapshot, FILE_NAMESPACE_ORDERING_ID, FILE_NAMESPACE_PROJECTION,
};

use crate::import_pipeline::context::ImportJobContext;

use super::{build::BuiltCatalog, CatalogDiagnosticLocator, NativeCatalogError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CatalogContent {
    Filesystem,
    BlueStoreInventory,
    StorageMember,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogCounts {
    pub files: u64,
    pub directories: u64,
    pub total_bytes: u64,
    pub warnings: u32,
    pub skipped: u32,
    pub failed: u32,
    pub incomplete_diagnostics: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogPublication {
    pub operation_id: String,
    pub attempt_id: String,
    pub generation: String,
    pub manifest: persistence_source::fjall::SourceGenerationManifest,
    pub batch_receipt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogNamespaceLocator {
    pub source: SourceRevisionRef,
    pub snapshot_id: String,
    pub query_sha256: String,
    pub ordering_id: String,
    pub projection: String,
    pub page_rows: u32,
    pub page_bytes: u64,
}

/// Native proof material; transport DTOs are owned by the command service.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogBuildResult {
    pub capture: SourceCaptureRef,
    #[serde(with = "super::platform")]
    pub platform: domain::DataSourcePlatform,
    pub content: CatalogContent,
    pub counts: CatalogCounts,
    pub publication: CatalogPublication,
    pub namespace: Option<CatalogNamespaceLocator>,
    pub diagnostics: Option<CatalogDiagnosticLocator>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogHandoff {
    pub case_id: String,
    pub source_id: String,
    pub acquisition_id: String,
    pub content: CatalogContent,
    pub counts: CatalogCounts,
    pub diagnostics: Option<CatalogDiagnosticLocator>,
    pub operation_id: String,
    pub attempt_id: String,
    pub batch_receipt: String,
}

impl CatalogNamespaceLocator {
    pub fn query(&self) -> NamespaceQuery {
        namespace_query(self.page_rows)
    }

    pub fn open(
        &self,
        case_root: &std::path::Path,
    ) -> Result<FileNamespaceSnapshot, NativeCatalogError> {
        let snapshot = open_namespace(case_root, &self.source, self.page_rows, self.page_bytes)?;
        if snapshot.snapshot_id() != self.snapshot_id
            || snapshot.query_sha256() != self.query_sha256
            || self.ordering_id != FILE_NAMESPACE_ORDERING_ID
            || self.projection != FILE_NAMESPACE_PROJECTION
        {
            return Err(NativeCatalogError::SourceIdentity);
        }
        Ok(snapshot)
    }
}

pub(super) fn published_result(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    catalog: BuiltCatalog,
    diagnostics: Option<CatalogDiagnosticLocator>,
    expected: Option<&SourceCaptureRef>,
    acquisition: &AcquisitionId,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    let (reference, content) =
        SourceRevisionRepo::new(ctx.conn).current(&ctx.case_id.0, &source.id.0)?;
    if expected.is_some_and(|capture| capture.source != reference)
        || content.acquisition_id != *acquisition
    {
        return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
    }
    let native = persistence_source::runtime::open_source_read_only(ctx.case_root, &source.id.0)?;
    let manifest = native.verified_catalog_manifest(&source.id.0, ctx.options.cancel_token)?;
    if matches!(
        source.kind,
        domain::DataSourceKind::LogicalDirectory | domain::DataSourceKind::LogicalArchive
    ) && content
        != SourceRevisionContent::observed(
            acquisition.clone(),
            catalog.stats.total_size,
            Some(format!("source-catalog:{}", manifest.immutable_data_digest)),
        )
    {
        return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
    }
    let operation_id = crate::import_pipeline::source_import_operation_id(&source.id, ctx.job_id);
    let operation = StorageControlRepo::new(ctx.conn)
        .find_operation(&operation_id)?
        .ok_or_else(|| transport::CommandError::internal("Catalog publication is missing"))?;
    if operation.state != StorageOperationState::Published
        || operation.expected_batch_digest.as_deref() != Some(catalog.projection_digest.as_str())
        || manifest.projection_batch_digest != catalog.projection_digest
        || manifest.attempt_id != ctx.job_id.0
    {
        return Err(
            transport::CommandError::internal("Catalog publication receipt differs").into(),
        );
    }
    let namespace = (catalog.content == CatalogContent::Filesystem)
        .then(|| published_namespace_locator(ctx.case_root, &reference, 512, 1024 * 1024))
        .transpose()?;
    let capture = SourceCaptureRef::new(reference, content.acquisition_id)
        .map_err(|_| NativeCatalogError::SourceIdentity)?;
    SourceRevisionRepo::new(ctx.conn).require_current(&capture.source)?;
    let result = CatalogBuildResult {
        capture,
        platform: {
            let storage =
                persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(ctx.conn)
                    .find_storage(&source.id)?
                    .ok_or(NativeCatalogError::SourceIdentity)?;
            domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))
                .map_err(transport::CommandError::from_service_error)?
        },
        content: catalog.content,
        counts: CatalogCounts {
            files: catalog.stats.file_count,
            directories: catalog.stats.dir_count,
            total_bytes: catalog.stats.total_size,
            warnings: ctx.counts.warning_count,
            skipped: ctx.counts.skipped_count,
            failed: ctx.counts.failed_count,
            incomplete_diagnostics: catalog.stats.incomplete_catalog_diagnostic_count() as u64,
        },
        publication: CatalogPublication {
            operation_id,
            attempt_id: ctx.job_id.0.clone(),
            generation: persistence_source::detail::generation_name(ctx.source_connection()?)?,
            manifest,
            batch_receipt: catalog.projection_digest,
        },
        namespace,
        diagnostics,
    };
    super::published::save(ctx, &result)?;
    StructureLifecycleRepo::new(ctx.conn).mark_source_catalog_handoff_published(
        &source.id.0,
        &result.publication.operation_id,
        &result.publication.attempt_id,
    )?;
    Ok(result)
}

fn open_namespace(
    root: &std::path::Path,
    source: &SourceRevisionRef,
    page_rows: u32,
    page_bytes: u64,
) -> Result<FileNamespaceSnapshot, NativeCatalogError> {
    Ok(FileNamespaceSnapshot::open(
        root,
        source.clone(),
        namespace_query(page_rows),
        None,
        page_bytes,
    )?)
}

pub fn published_namespace_locator(
    root: &std::path::Path,
    source: &SourceRevisionRef,
    page_rows: u32,
    page_bytes: u64,
) -> Result<CatalogNamespaceLocator, NativeCatalogError> {
    let snapshot = open_namespace(root, source, page_rows, page_bytes)?;
    Ok(CatalogNamespaceLocator {
        source: source.clone(),
        snapshot_id: snapshot.snapshot_id().into(),
        query_sha256: snapshot.query_sha256().into(),
        ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
        projection: FILE_NAMESPACE_PROJECTION.into(),
        page_rows,
        page_bytes,
    })
}

fn namespace_query(page_rows: u32) -> NamespaceQuery {
    NamespaceQuery {
        filters: BTreeSet::new(),
        fields: BTreeSet::from([FILE_NAMESPACE_PROJECTION.into()]),
        ordering: NamespaceOrdering::Native {
            ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
        },
        page_size: page_rows,
        cursor: None,
    }
}
