use std::collections::{BTreeMap, BTreeSet};

use super::StorageInventory;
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

impl StorageInventory {
    pub fn assess(&self, group: &ProtectionGroup) -> DomainAssessment {
        let mut result = DomainAssessment::default();
        let mut roots = BTreeMap::new();
        for (index, slot) in group.slots.iter().enumerate() {
            let mut found = false;
            for member in self.members.iter().filter(|m| m.slot == Some(*slot)) {
                found = true;
                for root in &member.roots {
                    let (copies, sources) = roots
                        .entry(root.identity())
                        .or_insert_with(|| (BTreeSet::new(), BTreeSet::new()));
                    copies.insert(index);
                    sources.insert(root.capture.source.source_id.clone());
                }
            }
            result.available += u32::from(found);
        }
        for (copies, sources) in roots.into_values() {
            if copies.len() > 1 {
                result.shared_roots.extend(sources.iter().cloned());
            }
            if result.available >= group.required
                && result.available - (copies.len() as u32) < group.required
            {
                result.lost_on_failure.extend(sources);
            }
        }
        let mut seen = BTreeSet::new();
        for domain in &group.placement_domains {
            if !seen.insert(domain) {
                result.shared_placement.insert(domain.clone());
            }
        }
        result
    }
}
