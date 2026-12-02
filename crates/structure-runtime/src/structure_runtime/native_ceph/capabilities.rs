use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::structure::{
    canonical_identity, canonical_identity_digest, CapabilityIntegrity, CapabilityKind,
    CapabilityRef, CoverageContext, NamespaceCoverage, SourceCaptureRef, TargetCoverage,
    VersionBoundary,
};
use import_core::native_catalog_service::{CatalogBuildResult, CatalogContent};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisProof;

use super::super::{frontier::CapabilityEntry, RuntimeError};
use super::{NativeCephResult, NativeCephSourceEvidence, NativeRbdPlan};

pub fn catalog_ceph_seed(
    result: &CatalogBuildResult,
    scope_id: &str,
    proof: &SnapshotAnalysisProof,
) -> Result<Option<CapabilityEntry>, RuntimeError> {
    if result.content != CatalogContent::BlueStoreInventory {
        return Ok(None);
    }
    if proof.receipt().source_revision != result.capture.source {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(Some(metadata_entry(
        &result.capture,
        scope_id,
        super::NATIVE_CEPH_PUBLISHED_ROLE,
        "native-catalog",
        &result.publication.manifest.immutable_data_digest,
        &result.publication.manifest.immutable_data_digest,
    )?))
}

pub fn published_ceph_seed(
    connection: &rusqlite::Connection,
    root: &Path,
    capture: &SourceCaptureRef,
    scope_id: &str,
    proof: &SnapshotAnalysisProof,
    cancel: &AtomicBool,
) -> Result<Option<CapabilityEntry>, RuntimeError> {
    proof
        .validate()
        .map_err(super::super::proof_state::classify)?;
    if proof.receipt().source_revision != capture.source {
        return Err(RuntimeError::InvalidOutput);
    }
    let Some(evidence) = super::evidence::query(connection, root, capture, cancel)? else {
        return Ok(None);
    };
    Ok(Some(metadata_entry(
        capture,
        scope_id,
        super::NATIVE_CEPH_PUBLISHED_ROLE,
        &proof.receipt().verifier_id,
        &evidence.manifest.immutable_data_digest,
        &evidence.manifest.immutable_data_digest,
    )?))
}

pub(super) fn source_entry(
    evidence: &NativeCephSourceEvidence,
    scope: &str,
) -> Result<CapabilityEntry, RuntimeError> {
    metadata_entry(
        &evidence.capture,
        scope,
        super::NATIVE_CEPH_SOURCE_ROLE,
        "native-ceph-source",
        &canonical_identity_digest("native-ceph-source-evidence-v1", evidence)?,
        &evidence.manifest.immutable_data_digest,
    )
}

pub(super) fn plan_entry(
    plan: &NativeRbdPlan,
    scope: &str,
) -> Result<CapabilityEntry, RuntimeError> {
    metadata_entry(
        &plan.anchor,
        scope,
        super::NATIVE_CEPH_RBD_PLAN_ROLE,
        "native-ceph-collection",
        &canonical_identity_digest("native-ceph-rbd-plan-v1", plan)?,
        &plan.descriptor_sha256,
    )
}

pub(super) fn expected(
    result: &NativeCephResult,
    scope: &str,
    proof: &SnapshotAnalysisProof,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    match result {
        NativeCephResult::Source { evidence, .. } => {
            let mut entries = vec![source_entry(evidence, scope)?];
            if let Some(locator) = &evidence.namespace {
                entries.push(super::publication::namespace_entry(
                    &evidence.capture,
                    locator,
                    &evidence.manifest,
                    &evidence.platform,
                    scope,
                    proof,
                )?);
            }
            Ok(entries)
        }
        NativeCephResult::Discovery(result) => {
            let mut entries = result
                .rbd
                .iter()
                .map(|plan| plan_entry(plan, scope))
                .collect::<Result<Vec<_>, _>>()?;
            if result.presence.state
                == ceph_reconstruction::ceph_reconstruction::CephFsPresenceState::Present
            {
                entries.push(metadata_entry(
                    &result.capture,
                    scope,
                    super::NATIVE_CEPHFS_PRESENCE_ROLE,
                    "native-ceph-collection",
                    &canonical_identity_digest("native-cephfs-presence-v1", &result.presence)?,
                    &canonical_identity_digest("native-cephfs-presence-inputs-v1", &result.inputs)?,
                )?);
            }
            Ok(entries)
        }
        NativeCephResult::Rbd(result) => super::publication::capabilities(result, scope, proof),
        NativeCephResult::CephFs {
            evidence, presence, ..
        } if presence.is_none() => {
            let locator = evidence
                .namespace
                .as_ref()
                .ok_or(RuntimeError::InvalidOutput)?;
            Ok(vec![super::publication::namespace_entry(
                &evidence.capture,
                locator,
                &evidence.manifest,
                &evidence.platform,
                scope,
                proof,
            )?])
        }
        NativeCephResult::CephFs { .. } => Ok(vec![]),
    }
}

fn metadata_entry(
    capture: &SourceCaptureRef,
    scope: &str,
    role: &str,
    verifier: &str,
    witness: &str,
    generation_digest: &str,
) -> Result<CapabilityEntry, RuntimeError> {
    let view = canonical_identity("native-source-view-v1", capture)?;
    let entry = CapabilityEntry {
        capability: CapabilityRef::new(
            canonical_identity("source-capture-v1", capture)?,
            view.clone(),
            CapabilityKind::MemberMetadata,
            capture.source.revision,
            CapabilityIntegrity::NativeVerified {
                verifier_id: verifier.into(),
                witness_sha256: witness.into(),
            },
            TargetCoverage::Namespace(NamespaceCoverage {
                manifest: None,
                context: CoverageContext {
                    view_id: view,
                    native_namespace: "ceph-published-source-metadata".into(),
                    version: VersionBoundary {
                        adapter_id: "native-ceph".into(),
                        native_kind: "published-generation".into(),
                        native_value: generation_digest.into(),
                        witness_sha256: witness.into(),
                    },
                },
                root_id: canonical_identity(
                    "native-ceph-evidence-root-v1",
                    &(capture, role, witness),
                )?,
                query_sha256: canonical_identity_digest("native-ceph-evidence-query-v1", &role)?,
                ordering_id: "native-ceph-evidence-identity-v1".into(),
                pages: vec![],
            }),
        )
        .map_err(|_| RuntimeError::InvalidOutput)?,
        scope_id: scope.into(),
        native_roles: BTreeSet::from([role.into()]),
    };
    entry.validate()?;
    Ok(entry)
}
