use std::collections::{BTreeMap, BTreeSet};

use super::{StorageInventory, StorageRoot};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProtectionGroup {
    pub layout: String,
    pub start: u64,
    /// Span ending at the exclusive upper bound of this mapping.
    pub length: u64,
    /// Within the span, each stride starts with this many protected bytes.
    pub stripe_bytes: u64,
    pub stride: u64,
    pub slots: Vec<u64>,
    pub required: u32,
    pub epoch: Option<u64>,
    pub pg: Option<u32>,
    pub placement_level: Option<String>,
    pub placement_domains: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DomainAssessment {
    pub available: u32,
    pub shared_roots: BTreeSet<String>,
    pub lost_on_failure: BTreeSet<String>,
    pub shared_placement: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub struct StorageDomains {
    pub shared_roots: BTreeSet<String>,
    pub groups: Vec<DomainAssessment>,
}

impl StorageInventory {
    pub fn assess_domains(&self) -> StorageDomains {
        let mut result = StorageDomains::default();
        if self.protection.is_empty() {
            let mut devices = BTreeMap::new();
            for member in &self.members {
                if self.kind == "md_raid" && member.slot.is_none() {
                    continue;
                }
                devices
                    .entry((&member.device_id, member.slot))
                    .or_insert_with(Vec::new)
                    .extend(&member.roots);
            }
            result.shared_roots = assess(devices.values(), 0).shared_roots;
            return result;
        }

        let mut slots = BTreeMap::new();
        for member in &self.members {
            if let Some(slot) = member.slot {
                slots
                    .entry(slot)
                    .or_insert_with(Vec::new)
                    .extend(&member.roots);
            }
        }
        for group in &self.protection {
            // DUP counts both copies even when they occupy the same device slot.
            let copies = group.slots.iter().filter_map(|slot| slots.get(slot));
            let mut risk = assess(copies, group.required);
            let mut seen = BTreeSet::new();
            for domain in &group.placement_domains {
                if !seen.insert(domain) {
                    risk.shared_placement.insert(domain.clone());
                }
            }
            result
                .shared_roots
                .extend(risk.shared_roots.iter().cloned());
            result.groups.push(risk);
        }
        result
    }
}

fn assess<'a>(
    copies: impl Iterator<Item = &'a Vec<&'a StorageRoot>>,
    required: u32,
) -> DomainAssessment {
    let mut result = DomainAssessment::default();
    let mut roots = BTreeMap::new();
    for (index, copy) in copies.enumerate() {
        result.available += 1;
        for root in copy {
            let (affected, sources) = roots
                .entry(root.identity())
                .or_insert_with(|| (BTreeSet::new(), BTreeSet::new()));
            affected.insert(index);
            sources.insert(&root.capture.source.source_id);
        }
    }
    for (affected, sources) in roots.into_values() {
        if affected.len() > 1 {
            result.shared_roots.extend(sources.iter().copied().cloned());
        }
        if result.available >= required && result.available - (affected.len() as u32) < required {
            result.lost_on_failure.extend(sources.into_iter().cloned());
        }
    }
    result
}
