use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::osdmap_evidence::{self, OsdMapEvidenceError, VerifiedOsdMapDocument};
use super::{RbdReplicaPolicy, ReplicaIdentity, ReplicaPolicyError};

const POOL_EVIDENCE_SCHEMA_VERSION: u32 = 1;
const POOL_EVIDENCE_KIND: &str = "rbd_pool_replication";
const POOL_EVIDENCE_FILE: &str = "pool-evidence.json";

/// The result of resolving a cluster's pool replication evidence.
///
/// Diagnostics are intentionally semantic and do not contain host paths or
/// raw evidence payloads. They are suitable for the coverage report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaPolicyResolution {
    pub policy: RbdReplicaPolicy,
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Error)]
pub enum PoolEvidenceError {
    #[error("pool replication evidence could not be read")]
    Read,
    #[error("pool replication evidence is not valid JSON")]
    Json,
    #[error("pool replication evidence has an invalid {0}")]
    Invalid(&'static str),
    #[error("pool replication evidence contains duplicate pool IDs")]
    DuplicatePool,
    #[error("multiple trusted pool records require an RBD data-pool binding")]
    PoolBindingRequired,
    #[error("requested RBD pool {pool_id} is absent from trusted replication evidence")]
    PoolNotFound { pool_id: i64 },
    #[error("trusted pool evidence is inconsistent with the imported OSD set")]
    ReplicaCountMismatch,
    #[error("trusted pool evidence is invalid: {0}")]
    Policy(#[from] ReplicaPolicyError),
    #[error("OSDMap/PoolMap evidence is invalid: {0}")]
    OsdMap(#[from] OsdMapEvidenceError),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PoolEvidenceDocument {
    schema_version: u32,
    cluster_id: String,
    evidence_kind: String,
    pools: Vec<PoolEvidenceRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PoolEvidenceRecord {
    pool_id: i64,
    size: u32,
    min_size: u32,
    source: String,
    epoch: Option<u64>,
    evidence_digest: Option<String>,
}

#[derive(Debug)]
pub struct LoadedClusterPolicyEvidence {
    osdmap: Option<VerifiedOsdMapDocument>,
    pools: Option<HashMap<i64, PoolEvidenceRecord>>,
}

impl LoadedClusterPolicyEvidence {
    pub fn load(case_root: &Path, cluster_id: &str) -> Result<Self, PoolEvidenceError> {
        validate_cluster_id(cluster_id)?;
        let osdmap = osdmap_evidence::load_verified(case_root, cluster_id)?;
        if osdmap.is_some() {
            return Ok(Self {
                osdmap,
                pools: None,
            });
        }
        let path = osdmap_evidence::evidence_path(case_root, cluster_id, POOL_EVIDENCE_FILE);
        let payload = match std::fs::read(&path) {
            Ok(payload) => payload,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    osdmap: None,
                    pools: None,
                });
            }
            Err(_) => return Err(PoolEvidenceError::Read),
        };
        let document: PoolEvidenceDocument =
            serde_json::from_slice(&payload).map_err(|_| PoolEvidenceError::Json)?;
        validate_document(&document, cluster_id)?;
        let pools = document
            .pools
            .into_iter()
            .map(|record| (record.pool_id, record))
            .collect();
        Ok(Self {
            osdmap: None,
            pools: Some(pools),
        })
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
                diagnostics: vec![format!(
                    "OSDMap epoch-bound policy validated with {} OSD identities",
                    resolution.osd_count
                )],
            });
        }
        let Some(pools) = &self.pools else {
            return Ok(strict_fallback("pool replication evidence unavailable"));
        };
        let record = match pool_id {
            Some(pool_id) => pools
                .get(&pool_id)
                .ok_or(PoolEvidenceError::PoolNotFound { pool_id })?,
            None if pools.len() == 1 => pools
                .values()
                .next()
                .ok_or(PoolEvidenceError::PoolBindingRequired)?,
            None => return Err(PoolEvidenceError::PoolBindingRequired),
        };
        if record.size as usize != observed_replica_count {
            return Err(PoolEvidenceError::ReplicaCountMismatch);
        }
        let policy = RbdReplicaPolicy::trusted_pool(
            record.pool_id,
            record.size,
            record.min_size,
            record.source.clone(),
            record.epoch,
            record.evidence_digest.clone(),
        )?;
        Ok(ReplicaPolicyResolution {
            policy,
            diagnostics: Vec::new(),
        })
    }
}

/// Resolve an explicit pool evidence document for a cluster.
///
/// A missing document is a supported legacy state and falls back to the
/// strict three-replica policy. A present but malformed or ambiguous document
/// is rejected; silently falling back would turn an explicit evidence-binding
/// failure into a valid-looking reconstruction. When no pool is known yet, a
/// single-record document is unambiguous; multiple records require a
/// descriptor-bound pool.
pub fn resolve_rbd_replica_policy(
    case_root: &Path,
    cluster_id: &str,
    pool_id: Option<i64>,
    observed_replica_count: usize,
) -> Result<ReplicaPolicyResolution, PoolEvidenceError> {
    LoadedClusterPolicyEvidence::load(case_root, cluster_id)?
        .resolve_policy(pool_id, observed_replica_count)
}

fn validate_cluster_id(cluster_id: &str) -> Result<(), PoolEvidenceError> {
    if cluster_id.is_empty()
        || cluster_id == "."
        || cluster_id == ".."
        || cluster_id.contains(['/', '\\'])
    {
        return Err(PoolEvidenceError::Invalid("cluster ID"));
    }
    Ok(())
}

fn validate_document(
    document: &PoolEvidenceDocument,
    expected_cluster_id: &str,
) -> Result<(), PoolEvidenceError> {
    if document.schema_version != POOL_EVIDENCE_SCHEMA_VERSION {
        return Err(PoolEvidenceError::Invalid("schema version"));
    }
    if document.cluster_id != expected_cluster_id {
        return Err(PoolEvidenceError::Invalid("cluster identity"));
    }
    if document.evidence_kind != POOL_EVIDENCE_KIND {
        return Err(PoolEvidenceError::Invalid("evidence kind"));
    }
    if document.pools.is_empty() {
        return Err(PoolEvidenceError::Invalid("pool records"));
    }
    let mut pool_ids = BTreeSet::new();
    for record in &document.pools {
        if !pool_ids.insert(record.pool_id) {
            return Err(PoolEvidenceError::DuplicatePool);
        }
        RbdReplicaPolicy::trusted_pool(
            record.pool_id,
            record.size,
            record.min_size,
            record.source.clone(),
            record.epoch,
            record.evidence_digest.clone(),
        )?;
    }
    Ok(())
}

fn strict_fallback(reason: &str) -> ReplicaPolicyResolution {
    ReplicaPolicyResolution {
        policy: RbdReplicaPolicy::strict_legacy(),
        diagnostics: vec![format!(
            "{reason}; fallback to strict legacy replica policy"
        )],
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ceph_reconstruction/pool_evidence.rs"]
mod tests;
