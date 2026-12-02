use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, canonical_identity_digest, ByteRange, CapabilityIntegrity, CapabilityKind,
    CapabilityRef, ConflictReason, MetadataFailure, NativeVersion, RevisionConsistency,
    SourceCaptureRef, StorageObjectVersion, StorageObjectVersionKind, TargetFailure,
    TargetSelector,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
    storage_object_repo::StorageObjectRepo,
};

use super::super::{frontier::CapabilityEntry, RuntimeError};

pub(super) const ROLE: &str = "registered-derived-block";
pub(super) const OPERATION: &str = "verify-derived-range";

pub(super) fn conflict(reason: ConflictReason) -> RuntimeError {
    RuntimeError::Target(TargetFailure::Conflicted { reason })
}

pub(super) fn unsupported() -> RuntimeError {
    RuntimeError::Target(TargetFailure::UnsupportedFeature {
        capability: CapabilityKind::BlockRange,
    })
}

pub(super) fn source_role(capture: &SourceCaptureRef) -> Result<String, RuntimeError> {
    Ok(canonical_identity(
        "registered-derived-capture-v1",
        capture,
    )?)
}

pub(super) fn view_id(
    connection: &rusqlite::Connection,
    capture: &SourceCaptureRef,
) -> Result<String, RuntimeError> {
    evidence_access::structure_access::registered_block_view_id(connection, &capture.source)
        .map_err(super::derived_plan::mapping_error)
}

pub(super) fn version(
    connection: &rusqlite::Connection,
    capture: &SourceCaptureRef,
) -> Result<StorageObjectVersion, RuntimeError> {
    let sources = DataSourceRepo::new(connection);
    let id = domain::DataSourceId(capture.source.source_id.clone());
    let kind = sources.source_kind(&id)?;
    if !matches!(
        kind,
        domain::DataSourceKind::MdRaid
            | domain::DataSourceKind::LvmLogicalVolume
            | domain::DataSourceKind::CephRbd
    ) {
        return Err(unsupported());
    }
    let revisions = SourceRevisionRepo::new(connection);
    let (current, content) =
        revisions.current(&capture.source.case_id, &capture.source.source_id)?;
    if current != capture.source || content.acquisition_id != capture.acquisition_id {
        return Err(conflict(ConflictReason::InputChanged));
    }
    let versions = StorageObjectRepo::new(connection)
        .versions_for_source(&capture.source.case_id, &capture.source.source_id)?;
    let matching = versions
        .into_iter()
        .filter(|version| {
            version.version_kind == StorageObjectVersionKind::DerivedOutput
                && content.metadata_identity.as_deref()
                    == Some(
                        if kind == domain::DataSourceKind::CephRbd {
                            source_kernel::derived_source_catalog::catalog_fingerprint(
                                &version.mapping_sha256,
                            )
                        } else {
                            version.id.0.clone()
                        }
                        .as_str(),
                    )
        })
        .collect::<Vec<_>>();
    let [version] = matching.as_slice() else {
        return Err(conflict(ConflictReason::NativeVersion));
    };
    validate_version(version, capture, &kind)?;
    validate_parents(connection, capture, version)?;
    Ok(version.clone())
}

fn validate_version(
    version: &StorageObjectVersion,
    capture: &SourceCaptureRef,
    kind: &domain::DataSourceKind,
) -> Result<(), RuntimeError> {
    version.validate().map_err(|_| {
        RuntimeError::Target(TargetFailure::CorruptMetadata {
            reason: MetadataFailure::InvalidStructure,
        })
    })?;
    let rebuilt = StorageObjectVersion::new(
        version.native_object_id.clone(),
        version.acquisition_ids.clone(),
        version.owner_source_id.clone(),
        version.derived_source_id.clone(),
        version.adapter_version.clone(),
        version.policy_version.clone(),
        version.mapping_sha256.clone(),
        version.parent_source_revisions.clone(),
        version.native_versions.clone(),
        version.consistency,
        version.version_kind,
    )
    .map_err(|_| conflict(ConflictReason::NativeVersion))?;
    if rebuilt.id != version.id
        || version.owner_source_id != capture.source.source_id
        || version.derived_source_id != capture.source.source_id
        || version.consistency != RevisionConsistency::Coherent
    {
        return Err(conflict(ConflictReason::NativeVersion));
    }
    if !version.native_versions.iter().all(|native| {
        matches!(
            (kind, native),
            (domain::DataSourceKind::MdRaid, NativeVersion::Md { .. })
                | (
                    domain::DataSourceKind::LvmLogicalVolume,
                    NativeVersion::LvmCommitted { .. }
                )
                | (
                    domain::DataSourceKind::CephRbd,
                    NativeVersion::CephRbd { .. }
                )
        )
    }) {
        return Err(conflict(ConflictReason::NativeVersion));
    }
    if version.native_versions.iter().any(|native| matches!(
        native, NativeVersion::CephRbd { lineage_sha256, .. } if lineage_sha256 != &version.mapping_sha256
    )) {
        return Err(conflict(ConflictReason::NativeVersion));
    }
    Ok(())
}

fn validate_parents(
    connection: &rusqlite::Connection,
    capture: &SourceCaptureRef,
    version: &StorageObjectVersion,
) -> Result<(), RuntimeError> {
    let revisions = SourceRevisionRepo::new(connection);
    let object = StorageObjectRepo::new(connection)
        .find(&version.storage_object_id)?
        .ok_or_else(unsupported)?;
    if object.case_id != capture.source.case_id || object.identity_state != "proven" {
        return Err(conflict(ConflictReason::MemberIdentity));
    }
    let mut registered = revisions.inputs(&capture.source.case_id, &capture.source.source_id)?;
    let mut expected = version.parent_source_revisions.clone();
    registered.sort_by(|a, b| a.source_id.cmp(&b.source_id));
    expected.sort_by(|a, b| a.source_id.cmp(&b.source_id));
    if expected.is_empty() || registered != expected {
        return Err(conflict(ConflictReason::MemberIdentity));
    }
    for parent in &expected {
        if parent.case_id != capture.source.case_id {
            return Err(conflict(ConflictReason::MemberIdentity));
        }
        if revisions.current(&parent.case_id, &parent.source_id)?.0 != *parent {
            return Err(conflict(ConflictReason::InputChanged));
        }
    }
    revisions.require_current(&capture.source)?;
    Ok(())
}

pub(super) fn seed(
    connection: &rusqlite::Connection,
    capture: &SourceCaptureRef,
    scope_id: &str,
    target_size: u64,
) -> Result<CapabilityEntry, RuntimeError> {
    let version = version(connection, capture)?;
    let view_id = view_id(connection, capture)?;
    let range = ByteRange::new(0, target_size).map_err(|_| RuntimeError::InvalidDefinition)?;
    let target = TargetSelector::Block {
        view_id: view_id.clone(),
        range,
    };
    Ok(CapabilityEntry {
        capability: CapabilityRef::new(
            target
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            view_id,
            CapabilityKind::BlockRange,
            capture.source.revision,
            CapabilityIntegrity::NativeVerified {
                verifier_id: "registered-storage-object-version/1".into(),
                witness_sha256: canonical_identity_digest(
                    "fixed-storage-object-version-v1",
                    &version,
                )?,
            },
            super::definition::requested_coverage(target_size, range),
        )
        .map_err(|_| RuntimeError::InvalidOutput)?,
        scope_id: scope_id.into(),
        native_roles: BTreeSet::from([ROLE.into(), source_role(capture)?]),
    })
}
