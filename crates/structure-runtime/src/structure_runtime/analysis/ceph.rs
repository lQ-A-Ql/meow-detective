mod osd;

use std::sync::atomic::Ordering;

use domain::structure::{
    CancellationScope, CapabilityKind, ConflictReason, EvidenceRequirement, MetadataFailure,
    SourceRevisionRef,
};
use persistence_source::repositories::CephFsNamespaceRepo;
use persistence_source::repositories::CephFsNamespaceRepoError;
use persistence_source::repositories::CEPHFS_NAMESPACE_DECODER_PROFILE;
use persistence_source::repositories::CEPHFS_NAMESPACE_SCHEMA_VERSION;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::DbError;

use serde_json::{json, Value};

use super::super::{ExecutionContext, RuntimeError};

pub(super) fn analyze_osd(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
) -> Result<Value, RuntimeError> {
    let mut control = open_control(context, source, CapabilityKind::MemberMetadata)?;
    control.with_read_snapshot(|transaction| {
        let output = osd::analyze(&transaction, context, source)?;
        check_cancel(context)?;
        require_revision(context, source)?;
        Ok(output)
    })
}

pub(super) fn analyze_namespace(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
    filesystem_identity: &str,
) -> Result<Value, RuntimeError> {
    if filesystem_identity.trim().is_empty() {
        return Err(RuntimeError::missing(
            EvidenceRequirement::NativeVersionWitness,
        ));
    }
    let mut control = open_control(context, source, CapabilityKind::Namespace)?;
    control.with_read_snapshot(|transaction| {
        let repository = CephFsNamespaceRepo::new(&transaction);
        let recorded = repository
            .find_manifest(filesystem_identity, &source.source_id)
            .map_err(namespace_error)?
            .ok_or_else(|| RuntimeError::missing(EvidenceRequirement::NamespacePage))?;
        if recorded.schema_version != CEPHFS_NAMESPACE_SCHEMA_VERSION
            || recorded.decoder_profile != CEPHFS_NAMESPACE_DECODER_PROFILE
        {
            return Err(RuntimeError::unsupported(CapabilityKind::Namespace));
        }
        if !recorded.published && recorded.completeness == "incomplete" {
            return Err(RuntimeError::missing(EvidenceRequirement::NamespacePage));
        }
        let manifest = repository
            .verify_published(filesystem_identity, &source.source_id)
            .map_err(namespace_error)?
            .ok_or_else(|| RuntimeError::missing(EvidenceRequirement::NamespacePage))?;
        let output = json!({
            "sourceRevision": source,
            "filesystemIdentity": manifest.filesystem_identity,
            "filesystemId": manifest.filesystem_id,
            "fsmapEpoch": manifest.fsmap_epoch,
            "rootInode": manifest.root_inode,
            "inputSha256": manifest.input_sha256,
            "projectionSha256": manifest.projection_sha256,
            "schemaVersion": manifest.schema_version,
            "decoderProfile": manifest.decoder_profile,
            "completeness": manifest.completeness,
            "published": manifest.published,
            "entryCount": manifest.entry_count,
            "inodeCount": manifest.inode_count,
            "diagnosticCount": manifest.diagnostic_count,
        });
        check_cancel(context)?;
        require_revision(context, source)?;
        Ok(output)
    })
}

fn open_control(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
    capability: CapabilityKind,
) -> Result<persistence_source::SourceReadSession, RuntimeError> {
    check_cancel(context)?;
    super::source::validate(context, source)?;
    let source_id = domain::DataSourceId(source.source_id.clone());
    let sources = DataSourceRepo::new(&context.connection);
    let storage = sources
        .find_storage(&source_id)?
        .ok_or_else(|| RuntimeError::missing(EvidenceRequirement::BackingVersion))?;
    if sources.case_id(&source_id)?.0 != source.case_id {
        return Err(RuntimeError::InvalidDefinition);
    }
    require_revision(context, source)?;
    if storage.storage_model != "source_db" {
        return Err(RuntimeError::unsupported(capability));
    }
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata")
        || storage.source_db_rel_path.is_none()
    {
        return Err(RuntimeError::missing(
            EvidenceRequirement::ReferencedContent,
        ));
    }
    let control = persistence_source::control::open_registered_source_db_read_only(
        &context.connection,
        context.case_root,
        &source_id,
    )
    .map_err(|error| match error {
        DbError::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
            RuntimeError::missing(EvidenceRequirement::BackingVersion)
        }
        error => RuntimeError::Database(error),
    })?;
    if persistence_source::control::source_id(&control)?.as_deref()
        != Some(source.source_id.as_str())
    {
        return Err(RuntimeError::corrupt(
            MetadataFailure::InconsistentReferences,
        ));
    }
    Ok(control)
}

fn require_revision(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
) -> Result<(), RuntimeError> {
    match SourceRevisionRepo::new(&context.connection).current(&source.case_id, &source.source_id) {
        Ok((current, _)) if current == *source => Ok(()),
        Ok(_) => Err(RuntimeError::conflicted(ConflictReason::InputChanged)),
        Err(error) if error.is_not_found() => Err(RuntimeError::missing(
            EvidenceRequirement::NativeVersionWitness,
        )),
        Err(error) => Err(RuntimeError::Database(error)),
    }
}

fn namespace_error(error: CephFsNamespaceRepoError) -> RuntimeError {
    match error {
        CephFsNamespaceRepoError::Invalid(_) => {
            RuntimeError::corrupt(MetadataFailure::InvalidStructure)
        }
        CephFsNamespaceRepoError::DeterminismConflict => {
            RuntimeError::conflicted(ConflictReason::NativeVersion)
        }
        CephFsNamespaceRepoError::Database(error) => RuntimeError::Database(error),
    }
}

fn check_cancel(context: &ExecutionContext<'_>) -> Result<(), RuntimeError> {
    if context.cancel.load(Ordering::Acquire) {
        return Err(RuntimeError::cancelled(CancellationScope::Run));
    }
    Ok(())
}
