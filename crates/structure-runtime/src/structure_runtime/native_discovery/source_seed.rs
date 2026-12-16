use std::collections::BTreeSet;

use domain::{
    structure::{
        canonical_identity, canonical_identity_digest, ByteCoverage, ByteRange,
        CapabilityIntegrity, CapabilityKind, CapabilityRef, CoverageContext, NamespaceCoverage,
        SourceCaptureRef, TargetCoverage, VersionBoundary,
    },
    DataSourceKind,
};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::super::{frontier::CapabilityEntry, RuntimeError};

pub(super) fn catalog_source_seed(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    capture: &SourceCaptureRef,
    scope_id: &str,
    kind: &DataSourceKind,
) -> Result<CapabilityEntry, RuntimeError> {
    capture
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let content = SourceRevisionRepo::new(connection)
        .find_revision(&capture.source)?
        .ok_or(RuntimeError::InvalidDefinition)?;
    if content.acquisition_id != capture.acquisition_id {
        return Err(RuntimeError::InvalidDefinition);
    }
    let view_id = canonical_identity("registered-source-view-v1", capture)?;
    let namespace = matches!(
        kind,
        DataSourceKind::LogicalDirectory
            | DataSourceKind::LogicalArchive
            | DataSourceKind::BtrfsPool
            | DataSourceKind::CephFs
    );
    let coverage = if namespace {
        let snapshot = content
            .metadata_identity
            .clone()
            .ok_or(RuntimeError::InvalidDefinition)?;
        TargetCoverage::Namespace(NamespaceCoverage {
            manifest: None,
            context: CoverageContext {
                view_id: view_id.clone(),
                native_namespace: kind.to_string(),
                version: VersionBoundary {
                    adapter_id: "registered-source".into(),
                    native_kind: kind.to_string(),
                    native_value: snapshot,
                    witness_sha256: canonical_identity_digest(
                        "registered-source-revision-v1",
                        &content,
                    )?,
                },
            },
            root_id: capture.source.source_id.clone(),
            query_sha256: canonical_identity_digest("native-catalog-source-query-v1", capture)?,
            ordering_id: "native-catalog-source-v1".into(),
            pages: vec![],
        })
    } else {
        if !matches!(
            kind,
            DataSourceKind::AndroidSparse | DataSourceKind::LocalDisk | DataSourceKind::NestedRange
        ) {
            return Err(RuntimeError::Target(
                domain::structure::TargetFailure::UnsupportedFeature {
                    capability: CapabilityKind::AcquiredBytes,
                },
            ));
        }
        let requested = if content.logical_size == 0 {
            vec![]
        } else {
            vec![ByteRange::new(0, content.logical_size)
                .map_err(|_| RuntimeError::InvalidDefinition)?]
        };
        TargetCoverage::Bytes(ByteCoverage {
            target_size: content.logical_size,
            requested: requested.clone(),
            verified: vec![],
            native_holes: vec![],
            unknown: requested,
            unreadable: vec![],
        })
    };
    Ok(CapabilityEntry {
        capability: CapabilityRef::new(
            canonical_identity("source-capture-v1", capture)?,
            view_id,
            if namespace {
                CapabilityKind::Namespace
            } else {
                CapabilityKind::AcquiredBytes
            },
            capture.source.revision,
            CapabilityIntegrity::Observed,
            coverage,
        )
        .map_err(|_| RuntimeError::InvalidOutput)?,
        scope_id: scope_id.into(),
        native_roles: BTreeSet::from([if *kind == DataSourceKind::CephFs {
            super::super::native_ceph::NATIVE_CEPHFS_PUBLISHED_ROLE.into()
        } else {
            super::FILESYSTEM_CANDIDATE_ROLE.into()
        }]),
    })
}
