use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Read,
    sync::atomic::{AtomicBool, Ordering},
};

use ceph_wire::{crc32c::ceph_crc32c, CephCursor, CephDecode};
use persistence_source::{repositories::CephBluestoreReadPlanSession, SourceReadSession};
use rados::{OSDMap, VersionedEncode};
use uuid::Uuid;

use super::super::{open_source_bound_bluestore_lvm, RadosObjectReader, RadosReplicaSource};
use super::{
    placement::Placement, validate_pools, OsdMapEvidenceError as Error, PoolRecord,
    VerifiedOsdMapDocument, MAX_EVIDENCE_BYTES, MAX_OSD_RECORDS, MAX_POOL_RECORDS,
};

/// A full map must be the latest local epoch on every authorized device.
pub fn load_native(
    replicas: &[RadosReplicaSource],
    cancel: &AtomicBool,
) -> Result<Option<VerifiedOsdMapDocument>, Error> {
    let mut agreed = None;
    for (index, replica) in replicas.iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let current = read_latest(replica)?;
        if index == 0 {
            agreed = current;
        } else if agreed != current {
            return Err(Error::InconsistentMaps);
        }
    }
    let Some((epoch, bytes)) = agreed else {
        return Ok(None);
    };
    let document = decode(&bytes, epoch)?;
    document.validate_membership(replicas.iter().map(|item| &item.identity))?;
    Ok(Some(document))
}

impl VerifiedOsdMapDocument {
    pub fn require_same_placement(&self, other: &Self) -> Result<(), Error> {
        if self.ceph_fsid != other.ceph_fsid
            || self.epoch != other.epoch
            || self.osds_by_id != other.osds_by_id
        {
            return Err(Error::InconsistentMaps);
        }
        for (&id, pool) in &self.pools {
            let native = other.pools.get(&id).ok_or(Error::InconsistentMaps)?;
            if pool.size != native.size
                || pool.min_size != native.min_size
                || pool.pg_num != native.pg_num
                || pool.pgp_num != native.pgp_num
                || pool.crush_rule != native.crush_rule
                || pool.pool_type != native.pool_type
                || (pool.placement.is_some()
                    && self.pool_placement(id)?.groups != other.pool_placement(id)?.groups)
            {
                return Err(Error::InconsistentMaps);
            }
        }
        Ok(())
    }
}

fn read_latest(replica: &RadosReplicaSource) -> Result<Option<(u32, Vec<u8>)>, Error> {
    let conn = SourceReadSession::open_at_path(&replica.source_db_path).map_err(|_| Error::Read)?;
    let session = CephBluestoreReadPlanSession::new(conn, &replica.inventory_id)
        .map_err(|_| Error::Invalid("BlueStore inventory"))?;
    let Some(epoch) = session.latest_osdmap_epoch().map_err(|_| Error::Read)? else {
        return Ok(None);
    };
    let name = format!("osdmap.{epoch}");
    let plan = session
        .find_object_read_plan_by_name(name.as_bytes(), -1, b"", "0000000000000000")
        .map_err(|_| Error::Invalid("OSDMap object read plan"))?
        .ok_or(Error::Invalid("latest full OSDMap"))?;
    let object = &plan.object;
    if object.decoded_shard != -1
        || object.object_key.is_some()
        || object.generation_hex != "ffffffffffffffff"
        || !(1..=MAX_EVIDENCE_BYTES).contains(&object.size)
    {
        return Err(Error::Invalid("OSDMap object identity or size"));
    }
    let mut bytes = vec![0; object.size as usize];
    let device = open_source_bound_bluestore_lvm(
        session.connection(),
        &replica.data_source_id,
        &replica.inventory_id,
    )
    .map_err(|_| Error::Invalid("OSDMap device binding"))?;
    RadosObjectReader::new(device, plan)
        .map_err(|_| Error::Invalid("OSDMap object layout"))?
        .read_exact(&mut bytes)
        .map_err(|_| Error::Read)?;
    Ok(Some((epoch, bytes)))
}

pub(super) fn decode(bytes: &[u8], epoch: u32) -> Result<VerifiedOsdMapDocument, Error> {
    // Ceph's full-map envelope ends with a CRC32C of the preceding bytes.
    let (body, checksum) = bytes.split_last_chunk::<4>().ok_or(Error::Checksum)?;
    let expected = u32::decode(&mut CephCursor::new(checksum)).map_err(|_| Error::Checksum)?;
    if ceph_crc32c(body) != expected {
        return Err(Error::Checksum);
    }
    let mut input = bytes;
    let map = OSDMap::decode_versioned(&mut input, 0)
        .map_err(|error| Error::Decode(error.to_string()))?;
    if !input.is_empty() || epoch == 0 || map.epoch.0 != epoch || map.fsid.is_zero() {
        return Err(Error::Invalid("native epoch or FSID"));
    }
    let osds_by_id = identities(&map)?;
    let digest = blake3::hash(bytes).to_hex().to_string();
    let pools = pools(&map, &digest)?;
    Ok(VerifiedOsdMapDocument {
        ceph_fsid: Uuid::from_bytes(map.fsid.bytes).to_string(),
        epoch: u64::from(epoch),
        binding: digest.clone(),
        digest,
        pools,
        osds_by_id,
    })
}

fn identities(map: &OSDMap) -> Result<HashMap<u32, Uuid>, Error> {
    let count = map.max_osd as usize;
    if !(1..=MAX_OSD_RECORDS).contains(&count)
        || map.osd_uuid.len() != count
        || map.osd_state.len() != count
        || map.osd_weight.len() != count
    {
        return Err(Error::Invalid("OSD identity vectors"));
    }
    let mut ids = HashMap::new();
    let mut uuids = BTreeSet::new();
    for (id, uuid) in map.osd_uuid.iter().enumerate() {
        if !map.exists(id as i32) {
            continue;
        }
        let uuid = Uuid::from_bytes(uuid.bytes);
        if uuid.is_nil() || !uuids.insert(uuid) {
            return Err(Error::Invalid("OSD UUID"));
        }
        ids.insert(id as u32, uuid);
    }
    Ok(ids)
}

fn pools(map: &OSDMap, digest: &str) -> Result<BTreeMap<i64, PoolRecord>, Error> {
    if !(1..=MAX_POOL_RECORDS).contains(&map.pools.len()) {
        return Err(Error::Invalid("pool count"));
    }
    let mut pools = BTreeMap::new();
    let mut remaining_slots = 1_048_576usize;
    for (&id, pool) in &map.pools {
        if pool.pool_type != 1 || pool.pg_num != pool.pgp_num {
            continue;
        }
        let pool_id = i64::try_from(id).map_err(|_| Error::Invalid("pool ID"))?;
        let mut record = PoolRecord {
            pool_id,
            pool_type: "replicated".into(),
            size: u32::from(pool.size),
            min_size: u32::from(pool.min_size),
            pg_num: pool.pg_num,
            pgp_num: pool.pgp_num,
            crush_rule: Some(u32::from(pool.crush_rule)),
            erasure: None,
            placement: None,
        };
        validate_pools(std::slice::from_ref(&record))?;
        remaining_slots = remaining_slots
            .checked_sub(record.pg_num as usize * record.size as usize)
            .ok_or(Error::Invalid("placement group budget"))?;
        record.placement = Placement::from_native(map, id, pool, digest)?;
        pools.insert(pool_id, record);
    }
    Ok(pools)
}
