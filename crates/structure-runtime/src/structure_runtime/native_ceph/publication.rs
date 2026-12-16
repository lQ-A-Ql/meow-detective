use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::{
    structure::{
        canonical_identity, canonical_identity_digest, ByteRange, CapabilityIntegrity,
        CapabilityKind, CapabilityRef, SourceCaptureRef, TargetSelector,
    },
    DataSourceId, DataSourceKind, DataSourcePlatform,
};
use import_core::native_catalog_service::CatalogNamespaceLocator;
use persistence_source::store::SourceGenerationManifest;
use persistence_sqlite::repositories::{
    catalog_publication_repo::CatalogPublicationRepo, datasource_repo::DataSourceRepo,
    source_revision_repo::SourceRevisionRepo, storage_object_repo::StorageObjectRepo,
};

use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisProof;

use super::super::{frontier::CapabilityEntry, RuntimeError};
use super::{NativeRbdPlan, NativeRbdPublication};

pub(super) fn query(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source_id: &DataSourceId,
    plan: NativeRbdPlan,
    cancel: &AtomicBool,
) -> Result<NativeRbdPublication, RuntimeError> {
    let sources = DataSourceRepo::new(connection);
    let case = sources.case_id(source_id)?;
    let (revision, content) = SourceRevisionRepo::new(connection).current(&case.0, &source_id.0)?;
    let capture = SourceCaptureRef::new(revision, content.acquisition_id)
        .map_err(|_| RuntimeError::InvalidOutput)?;
    let storage = sources
        .find_storage(source_id)?
        .ok_or(RuntimeError::InvalidOutput)?;
    let platform = DataSourcePlatform::from_storage_str(Some(&storage.platform))
        .map_err(|_| RuntimeError::InvalidOutput)?
        .as_storage_str()
        .to_string();
    let version = StorageObjectRepo::new(connection)
        .version_for_source(&case.0, &source_id.0)?
        .ok_or(RuntimeError::InvalidOutput)?;
    let publication = CatalogPublicationRepo::new(connection)
        .find(source_id)?
        .filter(|record| record.state == "published")
        .ok_or(RuntimeError::InvalidOutput)?;
    let native = persistence_source::runtime::open_source_read_only(root, &source_id.0)
        .and_then(|native| native.catalog_handle(&source_id.0))
        .map_err(super::errors::native)?;
    let manifest = native
        .verified_catalog_manifest(&source_id.0, cancel)
        .map_err(super::errors::native)?;
    let namespace = import_core::native_catalog_service::published_namespace_locator(
        root,
        &capture.source,
        512,
        1024 * 1024,
    )
    .map_err(super::errors::native)?;
    Ok(NativeRbdPublication {
        capture,
        platform,
        logical_size: content.logical_size,
        inputs: plan.inputs.clone(),
        version,
        publication: publication.into(),
        manifest,
        namespace,
        plan,
    })
}

pub(super) fn validate_stored(
    result: &NativeRbdPublication,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    cancel: &AtomicBool,
) -> Result<(), RuntimeError> {
    super::evidence::require_capture(connection, &result.capture)?;
    let source = &result.capture.source;
    let id = DataSourceId(source.source_id.clone());
    let sources = DataSourceRepo::new(connection);
    if sources.source_kind(&id)? != DataSourceKind::CephRbd || result.inputs != result.plan.inputs {
        return Err(RuntimeError::InvalidOutput);
    }
    let revisions = SourceRevisionRepo::new(connection);
    let mut expected = result
        .inputs
        .iter()
        .map(|input| input.capture.source.clone())
        .collect::<Vec<_>>();
    let mut actual = revisions.inputs(&source.case_id, &source.source_id)?;
    let mut version_inputs = result.version.parent_source_revisions.clone();
    for values in [&mut expected, &mut actual, &mut version_inputs] {
        values.sort_by(|left, right| left.source_id.cmp(&right.source_id));
    }
    if expected.is_empty()
        || actual != expected
        || version_inputs != expected
        || StorageObjectRepo::new(connection)
            .version_by_id(&source.case_id, &result.version.id.0)?
            .as_ref()
            != Some(&result.version)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    for parent in &result.inputs {
        super::evidence::require_capture(connection, &parent.capture)?;
    }
    let ids = result
        .inputs
        .iter()
        .map(|input| DataSourceId(input.capture.source.source_id.clone()))
        .collect::<Vec<_>>();
    let parents = source_reconstruction::derived_source_service::authorized::load_rbd_inputs(
        connection,
        root,
        &domain::CaseId(source.case_id.clone()),
        &ids,
        cancel,
    )
    .map_err(super::errors::derived)?;
    let descriptor = parents
        .descriptors
        .iter()
        .find(|descriptor| descriptor.metadata.id == result.plan.image_id)
        .ok_or(RuntimeError::InvalidOutput)?;
    let fingerprint =
        source_reconstruction::derived_source_service::authorized::validate_rbd_registration(
            connection,
            root,
            &id,
            &result.plan.ceph_scope_id,
            &parents,
            descriptor,
            &result.plan.policy,
        )
        .map_err(super::errors::derived)?;
    if fingerprint != result.version.mapping_sha256 {
        return Err(RuntimeError::InvalidOutput);
    }
    let plan = super::planning::plan(
        root,
        &result.plan.ceph_scope_id,
        &result.plan.anchor,
        &result.inputs,
        &parents,
        descriptor,
    )?;
    if plan != result.plan
        || !plan.coverage.is_complete()
        || !source_reconstruction::derived_source_service::verify_derived_source_catalog(
            connection,
            root,
            &domain::CaseId(source.case_id.clone()),
            &id,
        )
        .map_err(super::errors::derived)?
        || query(connection, root, &id, plan, cancel)? != *result
    {
        return Err(RuntimeError::InvalidOutput);
    }
    result
        .namespace
        .open(root)
        .map_err(super::errors::native)?
        .validate_current()
        .map_err(super::errors::native)?;
    Ok(())
}

pub(super) fn namespace_entry(
    capture: &SourceCaptureRef,
    locator: &CatalogNamespaceLocator,
    manifest: &SourceGenerationManifest,
    platform: &str,
    scope: &str,
    proof: &SnapshotAnalysisProof,
) -> Result<CapabilityEntry, RuntimeError> {
    let platform = DataSourcePlatform::from_storage_str(Some(platform))
        .map_err(|_| RuntimeError::InvalidOutput)?;
    let target = super::super::native_catalog::published_namespace_target(capture, locator)?;
    super::super::native_catalog::namespace_seed(
        capture,
        &target,
        locator,
        &manifest.immutable_data_digest,
        platform,
        scope,
        proof,
    )
}

pub(super) fn capabilities(
    result: &NativeRbdPublication,
    scope: &str,
    proof: &SnapshotAnalysisProof,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    let namespace = namespace_entry(
        &result.capture,
        &result.namespace,
        &result.manifest,
        &result.platform,
        scope,
        proof,
    )?;
    let view = evidence_access::structure_access::version_block_view_id(
        &result.capture.source,
        &result.version,
        &DataSourceKind::CephRbd,
    )
    .map_err(super::errors::native)?;
    let range = ByteRange::new(0, result.logical_size).map_err(|_| RuntimeError::InvalidOutput)?;
    let target = TargetSelector::Block {
        view_id: view.clone(),
        range,
    };
    let block = CapabilityEntry {
        capability: CapabilityRef::new(
            target.identity().map_err(|_| RuntimeError::InvalidOutput)?,
            view,
            CapabilityKind::BlockRange,
            result.capture.source.revision,
            CapabilityIntegrity::NativeVerified {
                verifier_id: "registered-storage-object-version/1".into(),
                witness_sha256: canonical_identity_digest(
                    "fixed-storage-object-version-v1",
                    &result.version,
                )?,
            },
            super::super::registered::requested_coverage(result.logical_size, range),
        )
        .map_err(|_| RuntimeError::InvalidOutput)?,
        scope_id: scope.into(),
        native_roles: BTreeSet::from([
            "registered-derived-block".into(),
            canonical_identity("registered-derived-capture-v1", &result.capture)?,
        ]),
    };
    Ok(vec![namespace, block])
}
