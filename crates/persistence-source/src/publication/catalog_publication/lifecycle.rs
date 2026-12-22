use persistence_sqlite::{CaseReadAccess, CaseWriteTx};

use super::{
    bind_view_attempt, ensure_not_cancelled, publish_source_build_db, seal_for, source_db_path,
    verify_finalized_source_db, verify_open_publication, CatalogProjection, CatalogPublication,
    CatalogPublicationRepo, DataSourceRepo, PublicationContext, StructureBuildRequest,
    StructurePublicationError, StructureViewAttemptRepo, STRUCTURE_VIEW_GENERATION,
};
use crate::control::paths::canonical_source_db_rel_path;
use crate::runtime::ReadOnlySourceStorageHandle;

pub fn publish_build(
    request: &mut StructureBuildRequest<'_>,
    digest: &str,
) -> Result<(), StructurePublicationError> {
    let context = request.context();
    ensure_not_cancelled(context.cancel)?;
    let publication = request.case_conn.with_immediate_tx(|transaction| {
        context.fence(transaction)?;
        let publication = CatalogPublicationRepo::new(transaction).prepare(
            &context.source.id,
            context.attempt.attempt_id(),
            context.fingerprint,
            &canonical_source_db_rel_path(&context.source.id),
            digest,
        )?;
        bind_attempt(transaction, context, digest)?;
        ensure_not_cancelled(context.cancel)?;
        Ok::<_, StructurePublicationError>(publication)
    })?;
    publish_source_build_db(
        context.case_root,
        &context.source.id,
        context.attempt.attempt_id(),
    )?;
    // Opening a just-published Fjall generation can replay journals and
    // recover indexes. Keep the handle pinned, but do that I/O before taking
    // the case writer lock; receipt and source checks still run at commit.
    let native = crate::runtime::open_source_read_only(context.case_root, &context.source.id.0)?;
    request.case_conn.with_immediate_tx(|transaction| {
        context.fence(transaction)?;
        bind_attempt(transaction, context, digest)?;
        CatalogPublicationRepo::new(transaction).mark_published(
            &context.source.id,
            &publication.attempt_id,
            &publication.seal,
        )?;
        finish_ready(transaction, context, &native)
    })
}

pub fn recover_prepared_publication(
    request: &mut StructureBuildRequest<'_>,
) -> Result<bool, StructurePublicationError> {
    let context = request.context();
    ensure_not_cancelled(context.cancel)?;
    let path = source_db_path(context.case_root, &context.source.id);
    let stored = CatalogPublicationRepo::new(&*request.case_conn).find(&context.source.id)?;
    let Some(publication) = stored else {
        return if path.exists() {
            Err(StructurePublicationError::InvalidPublication)
        } else {
            Ok(false)
        };
    };
    validate_receipt(&*request.case_conn, context, &publication)?;
    request
        .case_conn
        .with_immediate_tx(|transaction| context.fence(transaction))?;
    if !path.exists() {
        if publication.state != "prepared" {
            return Err(StructurePublicationError::InvalidPublication);
        }
        publish_source_build_db(
            context.case_root,
            &context.source.id,
            &publication.attempt_id,
        )?;
    }
    verify_finalized_source_db(&path, &context.source.id)?;
    let native = crate::runtime::open_source_read_only(context.case_root, &context.source.id.0)?;
    verify_native_generation(context, &publication, &native)?;
    request.case_conn.with_immediate_tx(|transaction| {
        context.fence(transaction)?;
        if CatalogPublicationRepo::new(transaction).find(&context.source.id)?
            != Some(publication.clone())
        {
            return Err(StructurePublicationError::InvalidPublication);
        }
        if publication.state == "prepared" {
            CatalogPublicationRepo::new(transaction).mark_published(
                &context.source.id,
                &publication.attempt_id,
                &publication.seal,
            )?;
        }
        finish_ready(transaction, context, &native)?;
        Ok(true)
    })
}

fn bind_attempt(
    transaction: &CaseWriteTx<'_>,
    context: PublicationContext<'_>,
    digest: &str,
) -> Result<(), StructurePublicationError> {
    bind_view_attempt(
        transaction,
        context.case_id,
        &context.source.id.0,
        context.fingerprint,
        context.attempt.attempt_id(),
        context.attempt.owner_id(),
        digest,
    )
}

fn finish_ready(
    transaction: &CaseWriteTx<'_>,
    context: PublicationContext<'_>,
    native: &ReadOnlySourceStorageHandle,
) -> Result<(), StructurePublicationError> {
    verify_open_publication(
        transaction,
        native,
        context.source,
        context.fingerprint,
        context.case_id,
        context.projection,
        context.validator,
    )?;
    DataSourceRepo::new(transaction).update_import_state(&context.source.id, "ready", None)?;
    context
        .attempt
        .finish_ready(transaction, &context.source.id, context.fingerprint)?;
    ensure_not_cancelled(context.cancel)
}

fn verify_native_generation(
    context: PublicationContext<'_>,
    publication: &CatalogPublication,
    native: &ReadOnlySourceStorageHandle,
) -> Result<(), StructurePublicationError> {
    let manifest = native.generation_manifest(&context.source.id.0)?;
    let snapshot = native.snapshot();
    if !native.source_projection_complete(&snapshot, &context.source.id.0)?
        || context.projection == CatalogProjection::Partition
            && !native.partition_projection_complete(&snapshot, &context.source.id.0)?
        || manifest.projection_batch_digest != context.fingerprint
        || manifest.immutable_data_digest != publication.catalog_digest
        || (publication.state == "prepared" && manifest.attempt_id != publication.attempt_id)
    {
        return Err(StructurePublicationError::InvalidPublication);
    }
    Ok(())
}

fn validate_receipt(
    connection: &(impl CaseReadAccess + ?Sized),
    context: PublicationContext<'_>,
    publication: &CatalogPublication,
) -> Result<(), StructurePublicationError> {
    let path = canonical_source_db_rel_path(&context.source.id);
    if publication.input_fingerprint != context.fingerprint
        || publication.source_db_rel_path != path
        || publication.seal
            != seal_for(
                &context.source.id.0,
                &publication.attempt_id,
                context.fingerprint,
                &path,
                &publication.catalog_digest,
            )
    {
        return Err(StructurePublicationError::InvalidPublication);
    }
    let attempt = StructureViewAttemptRepo::new(connection)
        .find_for_attempt(
            &context.case_id.0,
            &context.source.id.0,
            &publication.attempt_id,
        )?
        .ok_or(StructurePublicationError::InvalidPublication)?;
    if attempt.input_fingerprint != context.fingerprint
        || attempt.receipt != publication.catalog_digest
        || attempt.generation != STRUCTURE_VIEW_GENERATION
    {
        return Err(StructurePublicationError::InvalidPublication);
    }
    Ok(())
}
