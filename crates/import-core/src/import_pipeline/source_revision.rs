use super::context::ImportJobContext;
use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use domain::structure::{
    AcquisitionId, ByteRange, ReadIntent, ReadPriority, ReadVerification, SourceRevisionContent,
    SourceRevisionRef, StructureAttemptRef,
};
use evidence_access::source_runtime::CollectionInput;
use evidence_access::structure_access::{
    open_verified_view, plan_target_access, AccessTarget, TargetAccessRequest,
};
use persistence_sqlite::repositories::SourceRevisionRepo;

pub(crate) fn persist_collection_content(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    factory: &dyn evidence_core::EvidenceReaderFactory,
    revision: &SourceRevisionRef,
) -> Result<(), CatalogBuildError> {
    if let Some(plan) = &ctx.import_config.collection_plan {
        match plan.source_input(&source.source_path, &source.kind)? {
            CollectionInput::PhysicalManifest(content) => {
                evidence_access::source_runtime::persist_registered_content(
                    ctx.source_connection()?,
                    revision,
                    content,
                )?;
            }
            input => {
                input
                    .validate_revision(ctx.conn, revision)
                    .map_err(evidence_access::datasource_service::CollectionPlanError::from)?;
            }
        }
        verify_collection_access(ctx, factory, revision)?;
    }
    Ok(())
}

pub(crate) fn collection_revision_content(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    factory: &dyn evidence_core::EvidenceReaderFactory,
    acquisition: &AcquisitionId,
) -> Result<Option<SourceRevisionContent>, CatalogBuildError> {
    let Some(plan) = &ctx.import_config.collection_plan else {
        return Ok(None);
    };
    match plan.source_input(&source.source_path, &source.kind)? {
        CollectionInput::PhysicalManifest(content) => {
            if content.logical_size != factory.logical_size() {
                return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
            }
            Ok(Some(SourceRevisionContent::observed(
                acquisition.clone(),
                content.logical_size,
                Some(content.metadata_identity()),
            )))
        }
        CollectionInput::MappedVersion(mapped) => {
            mapped
                .validate_stored(ctx.conn, ctx.case_root)
                .map_err(evidence_access::datasource_service::CollectionPlanError::from)?;
            let (reference, content) =
                SourceRevisionRepo::new(ctx.conn).current(&ctx.case_id.0, &source.id.0)?;
            if reference != mapped.capture.source
                || content.acquisition_id != *acquisition
                || content.logical_size != factory.logical_size()
            {
                return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
            }
            Ok(Some(content))
        }
        CollectionInput::Virtual(_) | CollectionInput::Window { .. } => {
            Err(persistence_sqlite::DbError::SourceRevisionChanged.into())
        }
    }
}

fn verify_collection_access(
    ctx: &ImportJobContext<'_>,
    factory: &dyn evidence_core::EvidenceReaderFactory,
    revision: &SourceRevisionRef,
) -> Result<(), CatalogBuildError> {
    let length = factory.logical_size().min(4096);
    if length == 0 {
        return Ok(());
    }
    let collection = ctx
        .import_config
        .collection_plan
        .as_ref()
        .ok_or(CatalogBuildError::CollectionPlanMissing)?;
    let access = plan_target_access(
        TargetAccessRequest {
            target: AccessTarget::CollectionSource {
                collection,
                path: &ctx.import_config.source_path,
                kind: &ctx.import_config.kind,
            },
            source_revision: revision.clone(),
            ranges: Some(vec![ByteRange::new(0, length)?]),
            intent: ReadIntent::MetadataInspection,
            priority: ReadPriority::Normal,
            deadline_unix_ms: ctx.options.deadline_unix_ms,
            reorderable: true,
            consumers: vec!["import-runtime-access".into()],
            verification: ReadVerification::ContentDigest,
            attempt: Some(StructureAttemptRef {
                attempt_id: ctx.job_id.0.clone(),
                owner: "import-runtime".into(),
            }),
        },
        ctx.options.cancel_token,
    )?;
    let mut view = open_verified_view(access, ctx.options.cancel_token)?;
    let mut buffer = vec![0u8; length as usize];
    std::io::Read::read_exact(&mut view, &mut buffer)?;
    Ok(())
}

pub(super) fn require_current(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    identity: &evidence_access::source_runtime::SourceIdentity,
) -> Result<(), CatalogBuildError> {
    SourceRevisionRepo::new(conn)
        .require_current(&SourceRevisionRef {
            case_id: identity.case_id.clone(),
            source_id: identity.data_source_id.0.clone(),
            revision: identity.revision,
        })
        .map_err(CatalogBuildError::from)
}

pub(crate) fn validate_collection_inputs(
    ctx: &ImportJobContext<'_>,
) -> Result<(), CatalogBuildError> {
    let Some(plan) = &ctx.import_config.collection_plan else {
        return Ok(());
    };
    let member = ctx
        .import_config
        .import_set
        .as_ref()
        .ok_or(CatalogBuildError::CollectionMemberMissing)?;
    plan.validate_member_inputs(
        member.member_index as usize,
        &ctx.import_config.source_path,
        &ctx.import_config.kind,
        ctx.options.cancel_token,
    )
    .map_err(CatalogBuildError::from)
}

pub(crate) fn record_collection_verification(
    ctx: &ImportJobContext<'_>,
) -> Result<(), CatalogBuildError> {
    let Some(plan) = ctx.import_config.collection_plan.as_ref() else {
        return Ok(());
    };
    let identity = ctx
        .runtime
        .as_ref()
        .ok_or(CatalogBuildError::SourceRuntimeMissing)?
        .identity();
    let record = domain::structure::CollectionMemberVerification {
        source: SourceRevisionRef {
            case_id: identity.case_id.clone(),
            source_id: identity.data_source_id.0.clone(),
            revision: identity.revision,
        },
        collection_fingerprint: plan.content_fingerprint(),
    };
    require_current(ctx.conn, identity)?;
    let json = serde_json::to_string(&record)?;
    persistence_source::repositories::SourceMetaRepo::new(ctx.source_connection()?)
        .write(
            persistence_source::repositories::COLLECTION_MEMBER_VERIFICATION_KEY,
            &json,
        )
        .map_err(CatalogBuildError::from)
}
