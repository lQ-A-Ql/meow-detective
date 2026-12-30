use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::osdmap_evidence::{self, OsdMapEvidenceError, VerifiedOsdMapDocument};
use super::{RbdReplicaPolicy, ReplicaIdentity, ReplicaPolicyError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PoolPlacement {
    pub pool_id: i64,
    pub evidence_digest: String,
    pub erasure: bool,
    pub groups: Vec<domain::structure::ProtectionGroup>,
}

/// The result of resolving a cluster's pool replication evidence.
///
/// Diagnostics are intentionally semantic and do not contain host paths or
/// raw evidence payloads. They are suitable for the coverage report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaPolicyResolution {
    pub policy: RbdReplicaPolicy,
    pub protection: Vec<domain::structure::ProtectionGroup>,
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Error)]
pub enum PoolEvidenceError {
    #[error("trusted pool evidence is inconsistent with the imported OSD set")]
    ReplicaCountMismatch,
    #[error("trusted pool evidence is invalid: {0}")]
    Policy(#[from] ReplicaPolicyError),
    #[error("OSDMap/PoolMap evidence is invalid: {0}")]
    OsdMap(#[from] OsdMapEvidenceError),
    #[error("trusted pool evidence is unavailable")]
    PoolEvidenceUnavailable,
}

#[derive(Debug)]
pub struct LoadedClusterPolicyEvidence {
    osdmap: Option<VerifiedOsdMapDocument>,
}

impl LoadedClusterPolicyEvidence {
    pub fn pool_placements(
        &self,
        identities: &[ReplicaIdentity],
    ) -> Result<Vec<PoolPlacement>, OsdMapEvidenceError> {
        let Some(map) = &self.osdmap else {
            return Ok(Vec::new());
        };
        map.validate_membership(identities)?;
        map.pool_placements()
    }

    pub fn load(case_root: &Path, cluster_id: &str) -> Result<Self, PoolEvidenceError> {
        let osdmap = osdmap_evidence::load_verified(case_root, cluster_id)?;
        Ok(Self { osdmap })
    }

    pub fn validate_inventory_membership(
        &self,
        identities: &[ReplicaIdentity],
    ) -> Result<Option<usize>, OsdMapEvidenceError> {
        self.osdmap
            .as_ref()
            .map(|document| document.validate_membership(identities))
            .transpose()
    }

    pub fn resolve_policy(
        &self,
        pool_id: Option<i64>,
        observed_replica_count: usize,
    ) -> Result<ReplicaPolicyResolution, PoolEvidenceError> {
        if let Some(osdmap) = &self.osdmap {
            let resolution = osdmap.resolve_policy(pool_id)?;
            if resolution.policy.expected_count() != observed_replica_count {
                return Err(PoolEvidenceError::ReplicaCountMismatch);
            }
            return Ok(ReplicaPolicyResolution {
                policy: resolution.policy,
                protection: resolution.protection,
                diagnostics: vec![format!(
                    "OSDMap epoch-bound policy validated with {} OSD identities",
                    resolution.osd_count
                )],
            });
        }
        let _ = (pool_id, observed_replica_count);
        Err(PoolEvidenceError::PoolEvidenceUnavailable)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ceph_reconstruction/pool_evidence.rs"]
mod tests;
