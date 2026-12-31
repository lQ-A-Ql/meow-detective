use std::collections::{BTreeMap, BTreeSet};

use rados::{
    crush::{CrushMap, PgId, RuleOp, RuleType},
    OSDMap, PgPool,
};

use super::{valid_name, Location, OsdMapEvidenceError as Error, Placement};

impl Placement {
    pub(in crate::ceph_reconstruction::osdmap_evidence) fn from_native(
        map: &OSDMap,
        id: u64,
        pool: &PgPool,
        digest: &str,
    ) -> Result<Option<Self>, Error> {
        let crush = map.get_crush_map().ok_or(Error::PlacementNotProven)?;
        let crush_rule = u32::from(pool.crush_rule);
        let rule = crush
            .get_rule(crush_rule)
            .map_err(|_| Error::PlacementNotProven)?;
        let [take, choose, emit] = rule.steps.as_slice() else {
            return Ok(None);
        };
        if rule.rule_type != RuleType::Replicated
            || take.op != RuleOp::Take
            || choose.arg1 != 0
            || emit.op != RuleOp::Emit
        {
            return Ok(None);
        }
        let selected_type = crush.type_names.get(&choose.arg2).map(String::as_str);
        let level = match (choose.op, selected_type) {
            (RuleOp::ChooseLeafFirstN, Some(level @ ("host" | "rack"))) => level,
            // Direct OSD selection provides no host isolation guarantee. Compare
            // the actual hosting buckets so co-located replicas remain visible.
            (RuleOp::ChooseFirstN, Some("osd")) if choose.arg2 == 0 => "host",
            _ => return Ok(None),
        };
        let locations = locations(crush, take.arg1)?;
        let mut acting = BTreeMap::new();
        for seed in 0..pool.pg_num {
            let pg = PgId::new(id, seed);
            let osds = map
                .pg_to_acting_osds(&pg)
                .map_err(|_| Error::PlacementNotProven)?;
            if osds.len() != usize::from(pool.size)
                || osds.iter().any(|&osd| !map.exists(osd) || !map.is_up(osd))
            {
                return Ok(None);
            }
            acting.insert(seed, osds.into_iter().map(|osd| osd as u32).collect());
        }
        Ok(Some(Self {
            epoch: u64::from(map.epoch.0),
            map_binding_digest: digest.into(),
            crush_rule,
            failure_domain: level.into(),
            locations,
            acting,
        }))
    }
}

fn locations(crush: &CrushMap, root: i32) -> Result<BTreeMap<u32, Location>, Error> {
    let mut locations = BTreeMap::new();
    let mut visited = BTreeSet::new();
    let mut pending = vec![(root, None, None, 0)];
    while let Some((id, mut host, mut rack, depth)) = pending.pop() {
        if depth > 32 || !visited.insert(id) {
            return Err(Error::PlacementNotProven);
        }
        if id >= 0 {
            let host = host.ok_or(Error::PlacementNotProven)?;
            locations.insert(id as u32, Location { host, rack });
            continue;
        }
        let bucket = crush
            .get_bucket(id)
            .map_err(|_| Error::PlacementNotProven)?;
        let level = crush
            .type_names
            .get(&bucket.bucket_type)
            .map(String::as_str);
        if matches!(level, Some("host" | "rack")) {
            let name = crush
                .names
                .get(&id)
                .filter(|name| valid_name(name))
                .ok_or(Error::PlacementNotProven)?;
            if level == Some("host") {
                host = Some(name.clone());
            } else {
                rack = Some(name.clone());
            }
        }
        for &child in &bucket.items {
            pending.push((child, host.clone(), rack.clone(), depth + 1));
        }
    }
    Ok(locations)
}
