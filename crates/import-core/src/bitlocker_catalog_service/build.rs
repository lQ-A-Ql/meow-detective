use domain::{CaseId, DataSourceId};
use persistence_source::repositories::DataSourceRepo;
use persistence_source::store::clone_catalog_generation_from_read_default;
use persistence_source::store::SourceGenerationManifest;
use persistence_source::store::SourceReadHandle;
use persistence_source::SourceReadAccess;
use persistence_source::SourceWriteSession;
use persistence_sqlite::CaseReadAccess;
use std::path::PathBuf;

use super::{
    enumeration, publication, result::CatalogRecord, BitLockerCatalogError,
    BitLockerCatalogRequest, BitLockerCatalogResult,
};

pub(super) fn execute(
    request: BitLockerCatalogRequest<'_>,
) -> Result<BitLockerCatalogResult, BitLockerCatalogError> {
    request.identity.validate()?;
    super::active(request.cancel, request.deadline_unix_ms)?;
    if !request.connection.is_autocommit()
        || request
            .connection
            .database_path()
            .map(std::fs::canonicalize)
            .transpose()?
            != Some(request.case_root.join("app.db").canonicalize()?)
        || request.source.id.0 != request.identity.capture.source.source_id
        || request.work_key.is_empty()
    {
        return Err(BitLockerCatalogError::Identity);
    }
    super::require_capture(request.connection, &request.identity.capture)?;
    request
        .connection
        .with_immediate_tx(|transaction| (request.validate_publication)(transaction))?;
    request.input_lease.validate()?;
    if let Some(result) = publication::published_bitlocker_catalog(
        request.connection,
        request.case_root,
        request.identity,
        request.cancel,
    )? {
        return Ok(result);
    }
    let id = &request.source.id;
    let control = persistence_source::control::open_registered_source_db_read_only(
        request.connection,
        request.case_root,
        id,
    )?;
    if enumeration::partition_root(&control, id, request.identity.partition_index)?
        .is_some_and(|(_, placeholder)| !placeholder)
    {
        return Err(BitLockerCatalogError::Publication);
    }
    let build = CatalogBuild::create(&request, &control)?;
    let stats = enumeration::enumerate(
        &build.connection,
        &build.workspace,
        request.identity,
        request.plaintext,
        request.cancel,
        request.deadline_unix_ms,
    )?;
    let record = build.record(
        request.identity,
        request.work_key,
        request.connection,
        stats,
    )?;
    let digest = publication::seal(&build.connection, &record, request.cancel)?;
    let result = publication::publish(
        request.connection,
        request.case_root,
        &build.connection,
        &record,
        &digest,
        &build.parent_store,
        build.parent_sequence,
        request.input_lease,
        request.cancel,
        request.validate_publication,
    )?;
    build.discard_control(request.case_root, id)?;
    Ok(result)
}

struct CatalogBuild {
    connection: SourceWriteSession,
    workspace: PathBuf,
    parent_generation: String,
    parent_manifest: SourceGenerationManifest,
    generation: String,
    attempt: String,
    parent_store: SourceReadHandle,
    parent_sequence: u64,
}

impl CatalogBuild {
    fn discard_control(
        self,
        root: &std::path::Path,
        id: &DataSourceId,
    ) -> Result<(), BitLockerCatalogError> {
        drop(self.connection);
        persistence_source::publication::discard_source_build_db(root, id, &self.attempt)?;
        if self.workspace.exists() {
            let path = persistence_source::control::safe_existing_case_path(root, &self.workspace)?;
            let source_directory =
                persistence_source::control::source_dir(root, id).canonicalize()?;
            if path.parent() != Some(source_directory.as_path())
                || path.file_name().and_then(|name| name.to_str())
                    != Some(format!("bitlocker-catalog.{}", self.attempt).as_str())
            {
                return Err(BitLockerCatalogError::Publication);
            }
            std::fs::remove_dir_all(path)?;
        }
        Ok(())
    }

    fn create(
        request: &BitLockerCatalogRequest<'_>,
        control: &(impl SourceReadAccess + ?Sized),
    ) -> Result<Self, BitLockerCatalogError> {
        let id = &request.source.id;
        let parent_generation = persistence_source::control::generation_name(control)?;
        let parent_store = persistence_source::runtime::require_source_store(control)?;
        let parent_manifest = parent_store.pin_verified_immutable_catalog(&id.0, request.cancel)?;
        let parent_sequence = parent_store.catalog_update_sequence()?;
        let attempt = uuid::Uuid::new_v4().to_string();
        let generation = format!("source.fjall.build.{attempt}");
        let database =
            persistence_source::publication::source_build_db_path(request.case_root, id, &attempt)?;
        let database = persistence_source::control::safe_case_managed_destination(
            request.case_root,
            &database,
        )?;
        if database.exists() {
            return Err(BitLockerCatalogError::GenerationChanged);
        }
        let root = database
            .parent()
            .ok_or(BitLockerCatalogError::Publication)?;
        let target = clone_catalog_generation_from_read_default(
            &parent_store,
            &id.0,
            root.join(&generation),
            request.cancel,
            |_| {},
        )?;
        drop(target);
        let connection = SourceWriteSession::open_at_path(&database, &id.0)?;
        DataSourceRepo::new(&connection).upsert_source_local_metadata(
            &CaseId(request.identity.capture.source.case_id.clone()),
            request.source,
        )?;
        let workspace = root.join(format!("bitlocker-catalog.{attempt}"));
        Ok(Self {
            connection,
            workspace,
            parent_generation,
            parent_manifest,
            generation,
            attempt,
            parent_store,
            parent_sequence,
        })
    }

    fn record(
        &self,
        identity: &super::BitLockerCatalogIdentity,
        work_key: &str,
        case: &(impl CaseReadAccess + ?Sized),
        stats: evidence_access::file_service::EnumerationStats,
    ) -> Result<CatalogRecord, BitLockerCatalogError> {
        let storage = persistence_sqlite::repositories::DataSourceRepo::new(case)
            .find_storage(&DataSourceId(identity.capture.source.source_id.clone()))?
            .ok_or(BitLockerCatalogError::Identity)?;
        domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))
            .map_err(|_| BitLockerCatalogError::Identity)?;
        let incomplete = stats.incomplete_catalog_diagnostic_count() as u64;
        Ok(CatalogRecord {
            identity: identity.clone(),
            platform: storage.platform,
            counts: crate::native_catalog_service::CatalogCounts {
                files: stats.file_count,
                directories: stats.dir_count,
                total_bytes: stats.total_size,
                warnings: u32::try_from(stats.warnings.len())
                    .map_err(|_| BitLockerCatalogError::Publication)?,
                skipped: 0,
                failed: 0,
                incomplete_diagnostics: incomplete,
            },
            warnings: stats.warnings,
            parent_generation: self.parent_generation.clone(),
            parent_manifest: self.parent_manifest.clone(),
            generation: self.generation.clone(),
            attempt_id: self.attempt.clone(),
            work_key: work_key.into(),
        })
    }
}
