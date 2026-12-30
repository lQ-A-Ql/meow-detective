use std::collections::{BTreeMap, BTreeSet};

use domain::structure::ProtectionGroup;
use serde::{Deserialize, Serialize};

use super::{OsdMapEvidenceError, PoolRecord, VerifiedOsdMapDocument};
use crate::ceph_reconstruction::pool_evidence::PoolPlacement;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Erasure {
    technique: String,
    data_chunks: u32,
    coding_chunks: u32,
}

impl PoolRecord {
    pub(super) fn validate_layout(&self) -> Result<(), OsdMapEvidenceError> {
        match (self.pool_type.as_str(), &self.erasure) {
            ("replicated", None) => Ok(()),
            ("erasure", Some(profile))
                if profile.technique == "reed_sol_van"
                    && profile.data_chunks > 0
                    && profile.coding_chunks > 0
                    && profile.data_chunks.checked_add(profile.coding_chunks)
                        == Some(self.size) =>
            {
                Ok(())
            }
            _ => Err(OsdMapEvidenceError::UnsupportedPoolType),
        }
    }
}

impl VerifiedOsdMapDocument {
    pub(crate) fn pool_placements(&self) -> Result<Vec<PoolPlacement>, OsdMapEvidenceError> {
        let mut placements = Vec::new();
        for pool in self.pools.values() {
            if let Some(placement) = &pool.placement {
                placements.push(PoolPlacement {
                    pool_id: pool.pool_id,
                    evidence_digest: self.digest.clone(),
                    erasure: pool.erasure.is_some(),
                    groups: placement.verify(self, pool)?,
                });
            }
        }
        placements.sort_by_key(|item| item.pool_id);
        Ok(placements)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Placement {
    epoch: u64,
    map_binding_digest: String,
    crush_rule: u32,
    failure_domain: String,
    locations: BTreeMap<u32, Location>,
    acting: BTreeMap<u32, Vec<u32>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Location {
    host: String,
    rack: Option<String>,
}

impl Placement {
    pub(super) fn verify(
        &self,
        map: &VerifiedOsdMapDocument,
        pool: &PoolRecord,
    ) -> Result<Vec<ProtectionGroup>, OsdMapEvidenceError> {
        let invalid = OsdMapEvidenceError::PlacementNotProven;
        if self.epoch != map.epoch
            || self.map_binding_digest != map.binding
            || pool.crush_rule != Some(self.crush_rule)
            || self.acting.len() != pool.pg_num as usize
            || !matches!(self.failure_domain.as_str(), "host" | "rack")
        {
            return Err(invalid);
        }
        let mut groups = Vec::with_capacity(self.acting.len());
        let mut racks = BTreeMap::new();
        for (&pg, acting) in &self.acting {
            if pg >= pool.pg_num
                || acting.len() != pool.size as usize
                || acting.iter().collect::<BTreeSet<_>>().len() != acting.len()
            {
                return Err(invalid);
            }
            let mut placement_domains = Vec::with_capacity(acting.len());
            for osd in acting {
                let Some(location) = self.locations.get(osd) else {
                    return Err(invalid);
                };
                if !map.osds_by_id.contains_key(osd) || !valid_name(&location.host) {
                    return Err(invalid);
                }
                let domain = if self.failure_domain == "host" {
                    &location.host
                } else {
                    let Some(rack) = location.rack.as_ref().filter(|name| valid_name(name)) else {
                        return Err(invalid);
                    };
                    if racks
                        .insert(&location.host, rack)
                        .is_some_and(|prior| prior != rack)
                    {
                        return Err(invalid);
                    }
                    rack
                };
                placement_domains.push(domain.clone());
            }
            groups.push(ProtectionGroup {
                layout: match &pool.erasure {
                    Some(profile) => format!(
                        "EC {}+{} · CRUSH {}",
                        profile.data_chunks, profile.coding_chunks, self.crush_rule
                    ),
                    None => format!("CRUSH {}", self.crush_rule),
                },
                slots: acting.iter().copied().map(u64::from).collect(),
                required: pool
                    .erasure
                    .as_ref()
                    .map_or(1, |profile| profile.data_chunks),
                epoch: Some(map.epoch),
                pg: Some(pg),
                placement_level: Some(self.failure_domain.clone()),
                placement_domains,
                ..Default::default()
            });
        }
        Ok(groups)
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.trim() == name
        && !name.chars().any(char::is_control)
}
