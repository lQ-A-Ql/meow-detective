use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{
    canonical_identity, ByteRange, CanonicalIdentityError, SourceCaptureRef, SourceRevisionRef,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageRoot {
    pub capture: SourceCaptureRef,
    pub verified_container_sha256: Option<String>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum RootIdentity<'a> {
    Container(&'a str),
    AcquisitionSource(&'a str, &'a str),
}

impl StorageRoot {
    pub(super) fn identity(&self) -> RootIdentity<'_> {
        match &self.verified_container_sha256 {
            Some(digest) => RootIdentity::Container(digest),
            None => RootIdentity::AcquisitionSource(
                self.capture.acquisition_id.as_str(),
                &self.capture.source.source_id,
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageMember {
    pub source: SourceRevisionRef,
    pub device_id: String,
    pub slot: Option<u64>,
    pub role: String,
    pub range: Option<ByteRange>,
    pub native_version: String,
    pub roots: Vec<StorageRoot>,
    pub expected_members: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageInventory {
    pub kind: String,
    pub native_id: String,
    pub members: Vec<StorageMember>,
    pub missing_devices: BTreeSet<String>,
    pub protection: Vec<super::ProtectionGroup>,
}

impl StorageInventory {
    pub fn version_id(&self) -> Result<String, CanonicalIdentityError> {
        canonical_identity("storage-candidate-v1", self)
    }

    pub fn shared_roots(&self) -> BTreeSet<String> {
        if !self.protection.is_empty() {
            return self
                .protection
                .iter()
                .flat_map(|group| self.assess(group).shared_roots)
                .collect();
        }
        let mut roots = BTreeMap::new();
        for member in &self.members {
            if self.kind == "md_raid" && member.slot.is_none() {
                continue;
            }
            for root in &member.roots {
                let (owners, sources) = roots
                    .entry(root.identity())
                    .or_insert_with(|| (BTreeSet::new(), BTreeSet::new()));
                owners.insert((&member.device_id, member.slot));
                sources.insert(&root.capture.source.source_id);
            }
        }
        roots
            .into_values()
            .filter(|(owners, _)| owners.len() > 1)
            .flat_map(|(_, sources)| sources)
            .cloned()
            .collect()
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
        let md_events = self
            .members
            .first()
            .filter(|_| self.kind == "md_raid")
            .map(|first| &first.native_version);
        for member in &self.members {
            if md_events.is_some_and(|events| events != &member.native_version) {
                return "conflict";
            }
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
        if !self.missing_devices.is_empty()
            || (expected > 0 && devices.len() < expected as usize)
            || !self.missing_slots().is_empty()
        {
            return "missing";
        }
        "candidate"
    }
}

#[derive(Debug, Clone)]
pub struct StorageObjectRow {
    pub sequence: u64,
    pub current: bool,
    pub history_count: u64,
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
