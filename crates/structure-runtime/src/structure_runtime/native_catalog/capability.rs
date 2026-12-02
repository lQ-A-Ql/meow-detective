use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, CapabilityIntegrity, CapabilityKind, CapabilityRef, CoverageContext,
    NamespaceCoverage, SourceCaptureRef, TargetCoverage, TargetSelector, VersionBoundary,
};
use import_core::native_catalog_service::{CatalogBuildResult, CatalogNamespaceLocator};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisProof;

use super::{
    super::{frontier::CapabilityEntry, RuntimeError},
    NATIVE_CATALOG_ADAPTER, NATIVE_CATALOG_NAMESPACE_ROLE,
};

pub fn catalog_namespace_target(
    result: &CatalogBuildResult,
) -> Result<Option<TargetSelector>, RuntimeError> {
    let Some(locator) = &result.namespace else {
        return Ok(None);
    };
    if locator.source != result.capture.source {
        return Err(RuntimeError::InvalidOutput);
    }
    let target = TargetSelector::Namespace {
        view_id: canonical_identity("registered-source-view-v1", &result.capture)?,
        namespace_snapshot: locator.snapshot_id.clone(),
        root_id: namespace_root(result)?,
        query: locator.query(),
    };
    target.validate().map_err(|_| RuntimeError::InvalidOutput)?;
    Ok(Some(target))
}

pub fn catalog_namespace_seed(
    result: &CatalogBuildResult,
    scope_id: &str,
    proof: &SnapshotAnalysisProof,
) -> Result<Option<CapabilityEntry>, RuntimeError> {
    let Some(target) = catalog_namespace_target(result)? else {
        return Ok(None);
    };
    let locator = result
        .namespace
        .as_ref()
        .ok_or(RuntimeError::InvalidOutput)?;
    Ok(Some(namespace_seed(
        &result.capture,
        &target,
        locator,
        &result.publication.manifest.immutable_data_digest,
        result.platform,
        scope_id,
        proof,
    )?))
}

pub(in crate::structure_runtime) fn namespace_seed(
    capture: &SourceCaptureRef,
    target: &TargetSelector,
    locator: &CatalogNamespaceLocator,
    manifest_digest: &str,
    platform: domain::DataSourcePlatform,
    scope_id: &str,
    proof: &SnapshotAnalysisProof,
) -> Result<CapabilityEntry, RuntimeError> {
    let entry = CapabilityEntry {
        capability: CapabilityRef::new(
            target.identity().map_err(|_| RuntimeError::InvalidOutput)?,
            target.view_id().into(),
            CapabilityKind::Namespace,
            capture.source.revision,
            CapabilityIntegrity::NativeVerified {
                verifier_id: proof.receipt().verifier_id.clone(),
                witness_sha256: proof.receipt().output_sha256.clone(),
            },
            namespace_coverage(target, locator, manifest_digest)?,
        )
        .map_err(|_| RuntimeError::InvalidOutput)?,
        scope_id: scope_id.into(),
        native_roles: BTreeSet::from([
            NATIVE_CATALOG_NAMESPACE_ROLE.into(),
            format!("native-platform-{}", platform.as_storage_str()),
        ]),
    };
    entry.validate()?;
    Ok(entry)
}

pub(super) fn namespace_coverage(
    target: &TargetSelector,
    locator: &CatalogNamespaceLocator,
    manifest_digest: &str,
) -> Result<TargetCoverage, RuntimeError> {
    let TargetSelector::Namespace { root_id, .. } = target else {
        return Err(RuntimeError::InvalidOutput);
    };
    Ok(TargetCoverage::Namespace(NamespaceCoverage {
        manifest: None,
        context: CoverageContext {
            view_id: target.view_id().into(),
            native_namespace: locator.projection.clone(),
            version: VersionBoundary {
                adapter_id: NATIVE_CATALOG_ADAPTER.into(),
                native_kind: "published-catalog".into(),
                native_value: locator.snapshot_id.clone(),
                witness_sha256: manifest_digest.into(),
            },
        },
        root_id: root_id.clone(),
        query_sha256: locator.query_sha256.clone(),
        ordering_id: locator.ordering_id.clone(),
        pages: vec![],
    }))
}

pub fn published_namespace_seed(
    connection: &rusqlite::Connection,
    root: &std::path::Path,
    capture: &SourceCaptureRef,
    scope_id: &str,
    proof: &SnapshotAnalysisProof,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<CapabilityEntry, RuntimeError> {
    use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
    SourceRevisionRepo::new(connection).require_current(&capture.source)?;
    let (_, content) = SourceRevisionRepo::new(connection)
        .current(&capture.source.case_id, &capture.source.source_id)?;
    if content.acquisition_id != capture.acquisition_id
        || proof.receipt().source_revision != capture.source
    {
        return Err(RuntimeError::InvalidOutput);
    }
    let locator = import_core::native_catalog_service::published_namespace_locator(
        root,
        &capture.source,
        512,
        1024 * 1024,
    )
    .map_err(super::errors::catalog_error)?;
    let native =
        persistence_source::runtime::open_source_read_only(root, &capture.source.source_id)
            .and_then(|native| native.catalog_handle(&capture.source.source_id))
            .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?;
    let manifest = native
        .verified_catalog_manifest(&capture.source.source_id, cancel)
        .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?;
    let target = published_namespace_target(capture, &locator)?;
    let storage =
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(connection)
            .find_storage(&domain::DataSourceId(capture.source.source_id.clone()))?
            .ok_or(RuntimeError::InvalidOutput)?;
    let platform = domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))
        .map_err(|_| RuntimeError::InvalidOutput)?;
    namespace_seed(
        capture,
        &target,
        &locator,
        &manifest.immutable_data_digest,
        platform,
        scope_id,
        proof,
    )
}

pub(in crate::structure_runtime) fn published_namespace_target(
    capture: &SourceCaptureRef,
    locator: &CatalogNamespaceLocator,
) -> Result<TargetSelector, RuntimeError> {
    Ok(TargetSelector::Namespace {
        view_id: canonical_identity("native-source-view-v1", capture)?,
        namespace_snapshot: locator.snapshot_id.clone(),
        root_id: namespace_root_for(capture, &locator.snapshot_id)?,
        query: locator.query(),
    })
}
pub fn validate_capability(
    result: &CatalogBuildResult,
    entry: &CapabilityEntry,
    proof: &SnapshotAnalysisProof,
) -> Result<(), RuntimeError> {
    let expected = catalog_capabilities(result, &entry.scope_id, proof)?;
    if !expected.contains(entry) {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}

pub fn validate_capabilities(
    result: &CatalogBuildResult,
    scope_id: &str,
    entries: &[CapabilityEntry],
    proof: &SnapshotAnalysisProof,
) -> Result<(), RuntimeError> {
    let expected = catalog_capabilities(result, scope_id, proof)?;
    if entries != expected {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}

pub(super) fn catalog_capabilities(
    result: &CatalogBuildResult,
    scope_id: &str,
    proof: &SnapshotAnalysisProof,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    let namespace = catalog_namespace_seed(result, scope_id, proof)?;
    let ceph = super::super::native_ceph::catalog_ceph_seed(result, scope_id, proof)?;
    Ok(namespace.into_iter().chain(ceph).collect())
}

pub(super) fn namespace_root(result: &CatalogBuildResult) -> Result<String, RuntimeError> {
    let locator = result
        .namespace
        .as_ref()
        .ok_or(RuntimeError::InvalidOutput)?;
    namespace_root_for(&result.capture, &locator.snapshot_id)
}

pub(super) fn namespace_root_for(
    capture: &SourceCaptureRef,
    snapshot: &str,
) -> Result<String, RuntimeError> {
    Ok(canonical_identity(
        "native-catalog-namespace-root-v1",
        &(capture, snapshot),
    )?)
}
