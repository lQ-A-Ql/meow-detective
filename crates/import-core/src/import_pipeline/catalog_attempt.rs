use super::{context::ImportJobContext, source_import_operation_id, CatalogBuildError as Error};
use domain::{DataSource, JobId};
use evidence_core::EvidenceReaderFactory;
use persistence_source::{control, runtime, store, SourceWriteSession};
use persistence_sqlite::repositories::{StorageControlRepo, StorageOperationState};

/// Only an unsealed build owned by this operation can be replaced on retry.
pub(super) fn prepare(
    ctx: &ImportJobContext<'_>,
    source: &DataSource,
    conn: &SourceWriteSession,
    layout: &store::SourceBuildLayout,
    factory: Option<&dyn EvidenceReaderFactory>,
) -> Result<bool, Error> {
    ctx.check_active()?;
    let build = layout.build_path();
    let generation = format!("source.fjall.build.{}", layout.attempt_id());
    let prior = conn.generation_name()?;
    let target = conn.bound_generation_root(&source.id)?;
    let existing = build.try_exists()?;
    let operation_id = source_import_operation_id(&source.id, ctx.job_id);
    if StorageControlRepo::new(&*ctx.conn)
        .find_operation(&operation_id)?
        .is_some_and(|op| {
            !matches!(
                op.state,
                StorageOperationState::Planned | StorageOperationState::Running
            ) || op.expected_batch_digest.is_some()
        })
    {
        return Err(Error::SourceOperationMismatch);
    }
    if layout.published_path().try_exists()? {
        if prior != "source.fjall" || store::has_generation_markers(&target)? {
            return Err(Error::PublishedCatalogImmutable);
        }
        // Intake persists the physical manifest in the unsealed source store.
        let handle = runtime::require_source_store(conn)?;
        let catalog = store::CatalogRecordStore::from_read_handle(&handle);
        let snapshot = catalog.read_snapshot();
        if catalog.count(&snapshot, Some(&source.id.0))? == 0 {
            return Ok(true);
        }
        return Ok(false);
    }
    if existing && prior != generation {
        return Err(Error::PublicationPathMismatch);
    }
    if target.try_exists()?
        || crate::staging::staging_dir(ctx.case_root, &source.id.0).try_exists()?
    {
        let collection = ctx
            .import_config
            .collection_plan
            .as_ref()
            .map(|p| p.content_fingerprint());
        crate::resume::require_existing_view(
            conn,
            factory.ok_or(Error::SourceRuntimeMissing)?,
            collection.as_deref(),
        )?;
        crate::staging::StagingManifest::load(ctx.case_root, &source.id.0)?;
    }
    if let Some(old_job) = prior.strip_prefix("source.fjall.build.") {
        let id = source_import_operation_id(&source.id, &JobId(old_job.into()));
        let operation = StorageControlRepo::new(&*ctx.conn)
            .find_operation(&id)?
            .ok_or(Error::SourceOperationMissing)?;
        if operation.source_id.as_deref() != Some(&source.id.0)
            || operation.case_id != ctx.case_id.0
            || operation.attempt_id != old_job
            || operation.operation_kind != "source_import"
            || operation.expected_batch_digest.is_some()
            || matches!(
                operation.state,
                StorageOperationState::Published | StorageOperationState::Committed
            )
            || store::has_generation_markers(&target)?
        {
            return Err(Error::SourceOperationMismatch);
        }
        if old_job != ctx.job_id.0 && operation.state == StorageOperationState::Running {
            return Err(Error::GenerationInUse);
        }
    }
    let directory = control::source_dir(ctx.case_root, &source.id);
    let parent = control::safe_existing_case_path(ctx.case_root, &directory)?;
    if existing {
        let owned = control::safe_existing_case_path(ctx.case_root, &build)?;
        if owned != parent.join(&generation) {
            return Err(Error::PublicationPathMismatch);
        }
        let _guard = runtime::close_source_store_at_path(&owned)?.ok_or(Error::GenerationInUse)?;
        if conn.generation_name()? != generation || store::has_generation_markers(&owned)? {
            return Err(Error::SourceOperationMismatch);
        }
        ctx.check_active()?;
        let retired = parent.join(format!("abandoned-catalog.{}", uuid::Uuid::new_v4()));
        std::fs::rename(&owned, &retired)?;
        std::fs::remove_dir_all(retired)?;
    }
    std::fs::create_dir(&build)?;
    control::bind_generation_if_current(conn, &prior, &generation)?;
    Ok(true)
}
