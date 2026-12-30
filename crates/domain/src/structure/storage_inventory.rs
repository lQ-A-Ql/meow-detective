use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{canonical_identity, ByteRange, CanonicalIdentityError, SourceRevisionRef};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageMember {
    pub source: SourceRevisionRef,
    pub device_id: String,
    pub slot: Option<u64>,
    pub role: String,
    pub range: Option<ByteRange>,
    pub native_version: String,
    pub root_ids: BTreeSet<String>,
    pub roots_complete: bool,
    pub expected_members: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageInventory {
    pub kind: String,
    pub native_id: String,
    pub members: Vec<StorageMember>,
}

impl StorageInventory {
    pub fn version_id(&self) -> Result<String, CanonicalIdentityError> {
        canonical_identity("storage-candidate-v1", self)
    }

    pub fn shared_roots(&self) -> BTreeSet<String> {
        let mut roots = BTreeMap::new();
        let mut shared = BTreeSet::new();
        for member in &self.members {
            for root in &member.root_ids {
                let owner = (&member.device_id, member.slot);
                if roots
                    .insert(root, owner)
                    .is_some_and(|prior| prior != owner)
                {
                    shared.insert(root.clone());
                }
            }
        }
        shared
    }

    pub fn missing_slots(&self) -> Vec<u64> {
        if self.kind != "md_raid" {
            return Vec::new();
        }
        let slots: BTreeSet<_> = self
            .members
            .iter()
            .filter_map(|member| member.slot)
            .collect();
        (0..self.expected())
            .filter(|slot| !slots.contains(slot))
            .collect()
    }

    fn expected(&self) -> u64 {
        self.members
            .iter()
            .filter_map(|member| member.expected_members)
            .max()
            .unwrap_or(0)
    }

    pub fn state(&self) -> &'static str {
        let mut slots = BTreeSet::new();
        let mut devices = BTreeMap::new();
        let expected = self.expected();
        for member in &self.members {
            if let Some(previous) = devices.insert(&member.device_id, member) {
                if member.role.starts_with("lv:")
                    && member.role == previous.role
                    && member.slot == previous.slot
                    && member.native_version == previous.native_version
                    && member.expected_members == previous.expected_members
                {
                    continue;
                }
                return "conflict";
            }
            if member
                .expected_members
                .is_some_and(|value| value != expected)
                || member.slot.is_some_and(|slot| !slots.insert(slot))
            {
                return "conflict";
            }
        }
        if (expected > 0 && devices.len() < expected as usize) || !self.missing_slots().is_empty() {
            return "missing";
        }
        "candidate"
    }
}

#[derive(Debug, Clone)]
pub struct StorageObjectRow {
    pub sequence: u64,
    pub object_id: String,
    pub version_id: String,
    pub name: String,
    pub state: String,
    pub inventory: StorageInventory,
    pub publication_sources: Vec<String>,
    pub evidence_ids: Vec<String>,
}

#[derive(Debug)]
pub struct StorageObjectPage {
    pub objects: Vec<StorageObjectRow>,
    pub next_sequence: Option<u64>,
}
