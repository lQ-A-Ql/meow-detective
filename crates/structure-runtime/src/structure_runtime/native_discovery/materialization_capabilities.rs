use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, canonical_identity_digest, ByteRange, CapabilityIntegrity, CapabilityKind,
    CapabilityRef,
};

use super::super::{frontier::CapabilityEntry, RuntimeError};
use super::{DerivedPublicationResult, NativeStoragePlan};

pub(in crate::structure_runtime) fn expected_capabilities(
    result: &DerivedPublicationResult,
    scope_id: &str,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    let platform = domain::DataSourcePlatform::from_storage_str(Some(&result.platform))
        .map_err(|_| RuntimeError::InvalidOutput)?;
    if platform.as_storage_str() != result.platform {
        return Err(RuntimeError::InvalidOutput);
    }
    let is_namespace = matches!(result.plan.plan, NativeStoragePlan::Btrfs(_));
    let size = result.logical_size;
    let view = canonical_identity("native-source-view-v1", &result.capture)?;
    let coverage = if is_namespace {
        let locator = result
            .namespace
            .as_ref()
            .ok_or(RuntimeError::InvalidOutput)?;
        let version = domain::structure::VersionBoundary {
            adapter_id: "fs-btrfs".into(),
            native_kind: "published-btrfs-pool".into(),
            native_value: locator.snapshot_id.clone(),
            witness_sha256: result.manifest.immutable_data_digest.clone(),
        };
        domain::structure::TargetCoverage::Namespace(domain::structure::NamespaceCoverage {
            manifest: None,
            context: domain::structure::CoverageContext {
                view_id: view.clone(),
                native_namespace: result.version.storage_object_id.clone(),
                version,
            },
            root_id: canonical_identity(
                "native-catalog-namespace-root-v1",
                &(&result.capture, &locator.snapshot_id),
            )?,
            query_sha256: locator.query_sha256.clone(),
            ordering_id: locator.ordering_id.clone(),
            pages: vec![],
        })
    } else {
        super::super::registered::requested_coverage(
            size,
            ByteRange::new(0, size).map_err(|_| RuntimeError::InvalidOutput)?,
        )
    };
    let mut capabilities = vec![CapabilityEntry {
        capability: CapabilityRef::new(
            canonical_identity("source-capture-v1", &result.capture)?,
            view,
            if is_namespace {
                CapabilityKind::Namespace
            } else {
                CapabilityKind::BlockRange
            },
            result.capture.source.revision,
            CapabilityIntegrity::NativeVerified {
                verifier_id: "native-materialize".into(),
                witness_sha256: canonical_identity_digest("native-derived-publication-v1", result)?,
            },
            coverage,
        )
        .map_err(|_| RuntimeError::InvalidOutput)?,
        scope_id: scope_id.into(),
        native_roles: if is_namespace {
            BTreeSet::from([
                "native-catalog-namespace".into(),
                "btrfs-pool-namespace".into(),
                format!("native-platform-{}", platform.as_storage_str()),
            ])
        } else {
            BTreeSet::from([
                super::NATIVE_SOURCE_ROLE.into(),
                super::collection_scope::role(&result.plan.import_set_id)?,
            ])
        },
    }];
    if !is_namespace {
        capabilities.push(version_block_capability(result, scope_id)?);
    }
    Ok(capabilities)
}

fn version_block_capability(
    result: &DerivedPublicationResult,
    scope_id: &str,
) -> Result<CapabilityEntry, RuntimeError> {
    let kind = match &result.plan.plan {
        NativeStoragePlan::Md(_) => domain::DataSourceKind::MdRaid,
        NativeStoragePlan::Lvm(_) => domain::DataSourceKind::LvmLogicalVolume,
        NativeStoragePlan::Btrfs(_) => domain::DataSourceKind::BtrfsPool,
    };
    let range_view = evidence_access::structure_access::version_block_view_id(
        &result.capture.source,
        &result.version,
        &kind,
    )
    .map_err(super::validation::native_error)?;
    let range = ByteRange::new(0, result.logical_size).map_err(|_| RuntimeError::InvalidOutput)?;
    let target = domain::structure::TargetSelector::Block {
        view_id: range_view.clone(),
        range,
    };
    Ok(CapabilityEntry {
        capability: CapabilityRef::new(
            target.identity().map_err(|_| RuntimeError::InvalidOutput)?,
            range_view,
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
        scope_id: scope_id.into(),
        native_roles: BTreeSet::from([
            "registered-derived-block".into(),
            canonical_identity("registered-derived-capture-v1", &result.capture)?,
        ]),
    })
}
