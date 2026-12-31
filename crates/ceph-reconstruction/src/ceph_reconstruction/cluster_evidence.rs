use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Replication geometry and provenance for a single RBD data pool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename = "trusted_pool", rename_all = "camelCase")]
pub struct RbdReplicaPolicy {
    pool_id: i64,
    size: u32,
    min_size: u32,
    source: String,
    epoch: Option<u64>,
    evidence_digest: Option<String>,
}

impl RbdReplicaPolicy {
    pub fn trusted_pool(
        pool_id: i64,
        size: u32,
        min_size: u32,
        source: impl Into<String>,
        epoch: Option<u64>,
        evidence_digest: Option<String>,
    ) -> Result<Self, ReplicaPolicyError> {
        let policy = Self {
            pool_id,
            size,
            min_size,
            source: source.into().trim().to_string(),
            epoch,
            evidence_digest: evidence_digest
                .map(|digest| digest.trim().to_ascii_lowercase())
                .filter(|digest| !digest.is_empty()),
        };
        policy.validate()?;
        Ok(policy)
    }

    pub fn expected_count(&self) -> usize {
        self.size as usize
    }

    pub fn validate_for_pool(&self, pool_id: i64) -> Result<(), ReplicaPolicyError> {
        self.validate()?;
        if self.pool_id != pool_id {
            return Err(ReplicaPolicyError::PoolMismatch);
        }
        Ok(())
    }

    /// Length-prefixed fields in the RBD lineage fingerprint protocol.
    pub fn fingerprint(&self) -> String {
        let mut hasher = Sha256::new();
        let mut field = |value: &[u8]| {
            hasher.update((value.len() as u64).to_le_bytes());
            hasher.update(value);
        };
        field(b"meow-detective-rbd-policy-v1");
        field(b"trusted_pool");
        field(&self.pool_id.to_le_bytes());
        field(&self.size.to_le_bytes());
        field(&self.min_size.to_le_bytes());
        field(self.source.as_bytes());
        field(&self.epoch.unwrap_or(u64::MAX).to_le_bytes());
        field(
            self.evidence_digest
                .as_deref()
                .unwrap_or_default()
                .as_bytes(),
        );
        hex::encode(hasher.finalize())
    }

    pub(crate) fn validate(&self) -> Result<(), ReplicaPolicyError> {
        if self.pool_id < 0
            || self.size == 0
            || self.min_size == 0
            || self.min_size > self.size
            || self.source.is_empty()
            || self.source.contains(['/', '\\', '\0'])
        {
            return Err(ReplicaPolicyError::InvalidPoolEvidence);
        }
        if self
            .evidence_digest
            .as_deref()
            .is_some_and(|digest| !domain::digest::is_digest_256(digest))
        {
            return Err(ReplicaPolicyError::InvalidPoolEvidence);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReplicaPolicyError {
    #[error("invalid trusted pool replica evidence")]
    InvalidPoolEvidence,
    #[error("trusted pool evidence does not match the RBD data pool")]
    PoolMismatch,
}

/// Identity recovered from one source-local BlueStore/OSD inventory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplicaIdentity {
    pub osd_id: Option<u32>,
    pub osd_uuid: Option<String>,
    pub ceph_fsid: Option<String>,
}

impl ReplicaIdentity {
    pub fn from_inventory(
        osd_id: Option<u32>,
        osd_uuid: impl Into<String>,
        ceph_fsid: Option<String>,
    ) -> Self {
        Self {
            osd_id,
            osd_uuid: non_empty(osd_uuid.into()),
            ceph_fsid: ceph_fsid.and_then(non_empty),
        }
    }

    pub fn is_complete(&self) -> bool {
        self.osd_id.is_some() && self.osd_uuid.is_some() && self.ceph_fsid.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InventoryCoverageState {
    Complete,
    Incomplete,
    Conflicted,
    Indeterminate,
}

impl InventoryCoverageState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Incomplete => "incomplete",
            Self::Conflicted => "conflicted",
            Self::Indeterminate => "indeterminate",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryEvidence {
    pub source_id: String,
    pub inventory_id: String,
    pub identity: ReplicaIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryCoverageReport {
    pub policy: RbdReplicaPolicy,
    pub expected_count: usize,
    pub observed_count: usize,
    pub state: InventoryCoverageState,
    pub duplicate_inventory_ids: Vec<String>,
    pub duplicate_source_ids: Vec<String>,
    pub duplicate_osd_ids: Vec<u32>,
    pub ceph_fsids: Vec<String>,
    pub diagnostics: Vec<String>,
}

impl InventoryCoverageReport {
    pub fn is_complete(&self) -> bool {
        self.state == InventoryCoverageState::Complete
    }

    pub fn is_conflicted(&self) -> bool {
        self.state == InventoryCoverageState::Conflicted
    }
}

pub fn assess_inventory_coverage(
    evidence: &[InventoryEvidence],
    policy: &RbdReplicaPolicy,
) -> InventoryCoverageReport {
    let expected_count = policy.expected_count();
    let inventory_ids = evidence
        .iter()
        .map(|item| item.inventory_id.as_str())
        .collect::<Vec<_>>();
    let source_ids = evidence
        .iter()
        .map(|item| item.source_id.as_str())
        .collect::<Vec<_>>();
    let osd_ids = evidence
        .iter()
        .filter_map(|item| item.identity.osd_id)
        .collect::<Vec<_>>();
    let fsids = evidence
        .iter()
        .filter_map(|item| item.identity.ceph_fsid.as_deref())
        .collect::<BTreeSet<_>>();

    let duplicate_inventory_ids = duplicate_strings(&inventory_ids);
    let duplicate_source_ids = duplicate_strings(&source_ids);
    let duplicate_osd_ids = duplicate_numbers(&osd_ids);
    let ceph_fsids = fsids.iter().map(|value| (*value).to_string()).collect();
    let mut diagnostics = Vec::new();
    if evidence.len() != expected_count {
        diagnostics.push(format!(
            "inventory coverage is not closed: expected {expected_count}, observed {}",
            evidence.len()
        ));
    }
    if !duplicate_inventory_ids.is_empty() {
        diagnostics.push("inventory identities are duplicated".to_string());
    }
    if !duplicate_source_ids.is_empty() {
        diagnostics.push("data-source identities are duplicated".to_string());
    }
    if !duplicate_osd_ids.is_empty() {
        diagnostics.push("OSD identities are duplicated".to_string());
    }
    if fsids.len() > 1 {
        diagnostics.push("Ceph FSIDs conflict across inventory entries".to_string());
    }
    if evidence.iter().any(|item| !item.identity.is_complete()) {
        diagnostics.push("one or more inventory entries lack complete OSD identity".to_string());
    }

    let state = if !duplicate_inventory_ids.is_empty()
        || !duplicate_source_ids.is_empty()
        || !duplicate_osd_ids.is_empty()
        || fsids.len() > 1
    {
        InventoryCoverageState::Conflicted
    } else if evidence.len() != expected_count {
        InventoryCoverageState::Incomplete
    } else if evidence.iter().all(|item| item.identity.is_complete()) {
        InventoryCoverageState::Complete
    } else {
        InventoryCoverageState::Indeterminate
    };

    InventoryCoverageReport {
        policy: policy.clone(),
        expected_count,
        observed_count: evidence.len(),
        state,
        duplicate_inventory_ids,
        duplicate_source_ids,
        duplicate_osd_ids,
        ceph_fsids,
        diagnostics,
    }
}

fn non_empty(value: String) -> Option<String> {
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

fn duplicate_strings(values: &[&str]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut duplicates = BTreeSet::new();
    for value in values {
        if !seen.insert(*value) {
            duplicates.insert((*value).to_string());
        }
    }
    duplicates.into_iter().collect()
}

fn duplicate_numbers(values: &[u32]) -> Vec<u32> {
    let mut seen = BTreeSet::new();
    let mut duplicates = BTreeSet::new();
    for value in values {
        if !seen.insert(*value) {
            duplicates.insert(*value);
        }
    }
    duplicates.into_iter().collect()
}

#[cfg(test)]
#[path = "../../tests/unit/ceph_reconstruction/cluster_evidence.rs"]
mod tests;
