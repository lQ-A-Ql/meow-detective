use super::context::ImportJobContext;
use domain::structure::{
    AcquisitionId, ByteRange, ReadIntent, ReadPriority, ReadVerification, SourceRevisionContent,
    SourceRevisionRef, StructureAttemptRef,
};
use evidence_access::structure_access::{
    open_verified_view, plan_target_access, AccessTarget, TargetAccessRequest,
};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use source_kernel::connection::command_error_from_db;
use transport::CommandError;

pub(super) fn bind(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    factory: &dyn evidence_core::EvidenceReaderFactory,
    initialize: bool,
) -> Result<u64, CommandError> {
    let plan = ctx.import_config.collection_plan.as_ref();
    let content = plan
        .map(|plan| plan.source_content(&source.source_path, &source.kind))
        .transpose()
        .map_err(CommandError::from_typed_service_error)?;
    let metadata_identity = factory.metadata_identity().map(str::to_owned);
    let acquisition_id = AcquisitionId(
        ctx.import_config
            .import_set
            .as_ref()
            .map(|import_set| import_set.import_set_id.clone())
            .unwrap_or_else(|| source.id.0.clone()),
    );
    let content = match content {
        Some(content) => SourceRevisionContent::captured(
            acquisition_id.clone(),
            factory.logical_size(),
            metadata_identity,
            content.logical_sha256.clone(),
        ),
        None => SourceRevisionContent::observed(
            acquisition_id,
            factory.logical_size(),
            metadata_identity,
        ),
    };
    let revision = SourceRevisionRepo::new(ctx.conn)
        .bind(&ctx.case_id.0, &source.id.0, &content, initialize)
        .map_err(command_error_from_db)?;
    persist_collection_content(ctx, source, factory, &revision)?;
    Ok(revision.revision)
}

pub(crate) fn persist_collection_content(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    factory: &dyn evidence_core::EvidenceReaderFactory,
    revision: &SourceRevisionRef,
) -> Result<(), CommandError> {
    if let Some(plan) = &ctx.import_config.collection_plan {
        evidence_access::source_runtime::content::persist_registered_content(
            ctx.source_connection()?,
            revision,
            plan.source_content(&source.source_path, &source.kind)
                .map_err(CommandError::from_typed_service_error)?,
        )
        .map_err(command_error_from_db)?;
        verify_collection_access(ctx, factory, revision)?;
    }
    Ok(())
}

fn verify_collection_access(
    ctx: &ImportJobContext<'_>,
    factory: &dyn evidence_core::EvidenceReaderFactory,
    revision: &SourceRevisionRef,
) -> Result<(), CommandError> {
    let length = factory.logical_size().min(4096);
    if length == 0 {
        return Ok(());
    }
    let collection = ctx
        .import_config
        .collection_plan
        .as_ref()
        .ok_or_else(|| CommandError::internal("collection plan is missing"))?;
    let access = plan_target_access(
        TargetAccessRequest {
            target: AccessTarget::CollectionSource {
                collection,
                path: &ctx.import_config.source_path,
                kind: &ctx.import_config.kind,
            },
            source_revision: revision.clone(),
            ranges: Some(vec![ByteRange::new(0, length)
                .map_err(|error| CommandError::internal(error.to_string()))?]),
            intent: ReadIntent::MetadataInspection,
            priority: ReadPriority::Normal,
            deadline_unix_ms: None,
            reorderable: true,
            consumers: vec!["import-runtime-access".into()],
            verification: ReadVerification::ContentDigest,
            attempt: Some(StructureAttemptRef {
                attempt_id: ctx.job_id.0.clone(),
                owner: "import-runtime".into(),
            }),
        },
        ctx.options.cancel_token,
    )
    .map_err(|error| CommandError::from_service_error(error.to_string()))?;
    let mut view = open_verified_view(access, ctx.options.cancel_token)
        .map_err(|error| CommandError::from_service_error(error.to_string()))?;
    let mut buffer = vec![0u8; usize::try_from(length).unwrap_or(4096)];
    std::io::Read::read_exact(&mut view, &mut buffer)
        .map_err(|error| CommandError::from_service_error(error.to_string()))?;
    Ok(())
}

pub(super) fn require_current(
    conn: &rusqlite::Connection,
    identity: &evidence_access::source_runtime::SourceIdentity,
) -> Result<(), CommandError> {
    SourceRevisionRepo::new(conn)
        .require_current(&SourceRevisionRef {
            case_id: identity.case_id.clone(),
            source_id: identity.data_source_id.0.clone(),
            revision: identity.revision,
        })
        .map_err(command_error_from_db)
}

pub(crate) fn validate_collection_inputs(ctx: &ImportJobContext<'_>) -> Result<(), CommandError> {
    let Some(plan) = &ctx.import_config.collection_plan else {
        return Ok(());
    };
    let member = ctx
        .import_config
        .import_set
        .as_ref()
        .ok_or_else(|| CommandError::internal("Collection member identity missing"))?;
    plan.validate_member_inputs(
        member.member_index as usize,
        &ctx.import_config.source_path,
        &ctx.import_config.kind,
        ctx.options.cancel_token,
    )
    .map_err(CommandError::from_typed_service_error)
}

pub(crate) fn record_collection_verification(
    ctx: &ImportJobContext<'_>,
) -> Result<(), CommandError> {
    let Some(plan) = ctx.import_config.collection_plan.as_ref() else {
        return Ok(());
    };
    let identity = ctx
        .runtime
        .as_ref()
        .ok_or_else(|| CommandError::internal("Collection source runtime missing"))?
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
    let json = serde_json::to_string(&record).map_err(CommandError::from_service_error)?;
    persistence_sqlite::repositories::source_meta_repo::SourceMetaRepo::new(
        ctx.source_connection()?,
    )
    .write(
        persistence_sqlite::repositories::source_meta_repo::COLLECTION_MEMBER_VERIFICATION_KEY,
        &json,
    )
    .map_err(command_error_from_db)
}
