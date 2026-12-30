use std::{path::Path, sync::atomic::AtomicBool};

use ceph_reconstruction::ceph_reconstruction::{
    CephFsPresenceAssessment, CephFsPresenceEvidence, InventoryCoverageReport, RbdReplicaPolicy,
};
use domain::structure::{SourceCaptureRef, StorageObjectVersion};
use import_core::catalog::CatalogNamespaceLocator;
use persistence_source::store::SourceGenerationManifest;
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::SnapshotAnalysisProof;

use super::super::{
    frontier::CapabilityEntry,
    native_catalog::PublishedCatalogPublication,
    native_discovery::{NativeCatalogPublication, NativeInputBinding},
    ActivityDefinition, RuntimeError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeCephKvState {
    pub column_family_id: u32,
    pub column_family_name: String,
    pub largest_sequence: Option<u64>,
    pub latest_state_sha256: String,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeCephInventory {
    pub inventory_id: String,
    pub osd_id: Option<u32>,
    pub osd_uuid: String,
    pub ceph_fsid: Option<String>,
    pub device_role: String,
    pub semantic_sha256: Option<String>,
    pub omap_sha256: Option<String>,
    pub kv: Vec<NativeCephKvState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeCephSourceEvidence {
    pub capture: SourceCaptureRef,
    pub source_kind: domain::DataSourceKind,
    pub platform: String,
    pub publication: PublishedCatalogPublication,
    pub manifest: SourceGenerationManifest,
    pub inventories: Vec<NativeCephInventory>,
    pub presence: CephFsPresenceEvidence,
    pub namespace: Option<CatalogNamespaceLocator>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeRbdPlan {
    pub native_id: String,
    pub replicas: Vec<ceph_reconstruction::ceph_reconstruction::InventoryEvidence>,
    pub protection: Vec<domain::structure::ProtectionGroup>,
    pub ceph_scope_id: String,
    pub anchor: SourceCaptureRef,
    pub inputs: Vec<NativeInputBinding>,
    pub image_id: String,
    pub logical_size: u64,
    pub data_pool_id: i64,
    pub descriptor_blake3: String,
    pub policy: RbdReplicaPolicy,
    pub coverage: InventoryCoverageReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeCephDiscovery {
    pub placements: Vec<ceph_reconstruction::ceph_reconstruction::PoolPlacement>,
    pub capture: SourceCaptureRef,
    pub inputs: Vec<NativeInputBinding>,
    pub sources: Vec<NativeCephSourceEvidence>,
    pub ceph_scope_id: String,
    pub presence: CephFsPresenceAssessment,
    pub rbd: Vec<NativeRbdPlan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeRbdPublication {
    pub capture: SourceCaptureRef,
    pub platform: String,
    pub logical_size: u64,
    pub inputs: Vec<NativeInputBinding>,
    pub plan: NativeRbdPlan,
    pub version: StorageObjectVersion,
    pub publication: NativeCatalogPublication,
    pub manifest: SourceGenerationManifest,
    pub namespace: CatalogNamespaceLocator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "operation",
    content = "result",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum NativeCephResult {
    Source {
        inputs: Vec<NativeInputBinding>,
        evidence: NativeCephSourceEvidence,
    },
    Discovery(NativeCephDiscovery),
    Rbd(Box<NativeRbdPublication>),
    CephFs {
        inputs: Vec<NativeInputBinding>,
        evidence: NativeCephSourceEvidence,
        presence: Option<CephFsPresenceAssessment>,
    },
}

impl NativeCephResult {
    pub fn source_capture(&self) -> &SourceCaptureRef {
        match self {
            Self::Source { evidence, .. } | Self::CephFs { evidence, .. } => &evidence.capture,
            Self::Discovery(result) => &result.capture,
            Self::Rbd(result) => &result.capture,
        }
    }

    pub fn inputs(&self) -> &[NativeInputBinding] {
        match self {
            Self::Source { inputs, .. } | Self::CephFs { inputs, .. } => inputs,
            Self::Discovery(result) => &result.inputs,
            Self::Rbd(result) => &result.inputs,
        }
    }

    pub fn is_derived(&self) -> bool {
        matches!(self, Self::Rbd(_))
    }

    pub fn source_complete(&self) -> Option<bool> {
        match self {
            Self::Rbd(_) => Some(true),
            Self::Source { .. } | Self::Discovery(_) | Self::CephFs { .. } => None,
        }
    }

    pub fn validate_binding(
        &self,
        activity: &ActivityDefinition,
        capabilities: &[CapabilityEntry],
        proof: &SnapshotAnalysisProof,
    ) -> Result<(), RuntimeError> {
        super::validation::validate_binding(self, activity, capabilities, proof)
    }

    pub fn validate_stored(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), RuntimeError> {
        match self {
            Self::Source { evidence, .. } => {
                let actual = super::evidence::query(connection, root, &evidence.capture, cancel)?
                    .ok_or(RuntimeError::InvalidOutput)?;
                if actual != *evidence {
                    return Err(RuntimeError::InvalidOutput);
                }
                Ok(())
            }
            Self::Discovery(result) => {
                super::planning::validate_stored(result, connection, root, cancel)
            }
            Self::Rbd(result) => {
                super::publication::validate_stored(result, connection, root, cancel)
            }
            Self::CephFs {
                evidence, presence, ..
            } => super::cephfs::validate_stored(
                evidence,
                presence.as_ref(),
                connection,
                root,
                cancel,
            ),
        }
    }
}
