use std::collections::BTreeSet;

use domain::{
    structure::{
        canonical_identity, canonical_identity_digest, ByteCoverage, ByteRange,
        CapabilityIntegrity, CapabilityKind, CapabilityRef, CoverageContext, NamespaceCoverage,
        SourceCaptureRef, SourceRevisionContent, TargetCoverage, VersionBoundary,
    },
    DataSourceId, DataSourceKind,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::{SourceRevisionRepo, StructureLifecycleRepo};

use super::{
    super::{frontier::CapabilityEntry, RuntimeError},
    NATIVE_PUBLISHED_SOURCE_ROLE,
};

pub(super) const METADATA_ONLY_ROLE: &str = "native-published-metadata-only";

pub fn published_source_seed(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    capture: &SourceCaptureRef,
    scope_id: &str,
) -> Result<CapabilityEntry, RuntimeError> {
    capture
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let sources = DataSourceRepo::new(connection);
    let id = DataSourceId(capture.source.source_id.clone());
    if sources.case_id(&id)?.0 != capture.source.case_id {
        return Err(RuntimeError::InvalidDefinition);
    }
    // This read-only entry point cannot finish an interrupted publication.
    // Do not seed a published catalog capability while its handoff is pending.
    if StructureLifecycleRepo::new(connection)
        .source_catalog_handoff(&capture.source.case_id, &id.0)?
        .is_some_and(|handoff| handoff.status == "prepared")
    {
        return Err(super::errors::catalog_error(
            import_core::catalog::NativeCatalogError::CatalogResultUnavailable,
        ));
    }
    let kind = sources.source_kind(&id)?;
    let mut roles = BTreeSet::from([NATIVE_PUBLISHED_SOURCE_ROLE.into()]);
    if sources
        .find_storage(&id)?
        .is_some_and(|storage| storage.import_state == "ready_metadata")
    {
        roles.insert(METADATA_ONLY_ROLE.into());
    }
    if matches!(kind, DataSourceKind::Raw | DataSourceKind::E01) {
        let mut entry = super::super::registered_source_seed(connection, capture, scope_id)?;
        entry.native_roles = roles;
        return Ok(entry);
    }
    let content = SourceRevisionRepo::new(connection)
        .find_revision(&capture.source)?
        .ok_or(RuntimeError::InvalidDefinition)?;
    if content.acquisition_id != capture.acquisition_id {
        return Err(RuntimeError::InvalidDefinition);
    }
    let view_id = canonical_identity("registered-source-view-v1", capture)?;
    let coverage = published_coverage(kind, &content, capture, &view_id)?;
    let namespace = matches!(coverage, TargetCoverage::Namespace(_));
    let entry = CapabilityEntry {
        capability: CapabilityRef::new(
            canonical_identity("source-capture-v1", capture)?,
            view_id,
            if namespace {
                CapabilityKind::Namespace
            } else {
                CapabilityKind::BlockRange
            },
            capture.source.revision,
            CapabilityIntegrity::Observed,
            coverage,
        )
        .map_err(|_| RuntimeError::InvalidDefinition)?,
        scope_id: scope_id.into(),
        native_roles: roles,
    };
    entry.validate()?;
    Ok(entry)
}

fn published_coverage(
    kind: DataSourceKind,
    content: &SourceRevisionContent,
    capture: &SourceCaptureRef,
    view_id: &str,
) -> Result<TargetCoverage, RuntimeError> {
    let namespace = matches!(
        kind,
        DataSourceKind::LogicalDirectory
            | DataSourceKind::LogicalArchive
            | DataSourceKind::BtrfsPool
            | DataSourceKind::CephFs
    );
    let coverage = if namespace {
        TargetCoverage::Namespace(NamespaceCoverage {
            manifest: None,
            context: CoverageContext {
                view_id: view_id.into(),
                native_namespace: kind.to_string(),
                version: VersionBoundary {
                    adapter_id: "registered-source".into(),
                    native_kind: kind.to_string(),
                    native_value: content
                        .metadata_identity
                        .clone()
                        .ok_or(RuntimeError::InvalidDefinition)?,
                    witness_sha256: canonical_identity_digest(
                        "registered-source-revision-v1",
                        &content,
                    )?,
                },
            },
            root_id: capture.source.source_id.clone(),
            query_sha256: canonical_identity_digest("published-catalog-candidate-v1", capture)?,
            ordering_id: "published-catalog-candidate-v1".into(),
            pages: vec![],
        })
    } else {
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
    Ok(coverage)
}
