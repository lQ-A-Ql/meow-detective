use std::collections::BTreeMap;

use domain::structure::{
    canonical_identity, NativeObjectId, RunOwner, StorageInventory, StorageMember,
    StorageObjectVersion, StorageProposal,
};

use super::{params, DbError, DbResult, StorageObjectRepo};

impl<M: crate::CaseWriteMode> StorageObjectRepo<'_, M> {
    pub fn record_member(
        &self,
        owner: &RunOwner,
        kind: &str,
        native_id: &str,
        member: &StorageMember,
        receipt: &str,
    ) -> DbResult<String> {
        let source = &member.source;
        if source.case_id != owner.key.case_id || member.expected_members.is_some_and(|n| n > 4096)
        {
            return Err(DbError::System("invalid storage member".into()));
        }
        let id = canonical_identity("storage-member-v1", &(kind, native_id, member))
            .map_err(|error| DbError::System(error.to_string()))?;
        self.conn.execute(
            "INSERT INTO storage_member_facts(id,case_id,source_id,revision,kind,native_id,member_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO NOTHING",
            params![
                id, source.case_id, source.source_id, source.revision, kind, native_id,
                serde_json::to_string(member).map_err(|error| DbError::System(error.to_string()))?
            ],
        )?;
        self.conn.execute(
            "INSERT INTO storage_run_members(case_id,run_id,attempt_id,member_id,receipt_id)
             VALUES (?1,?2,?3,?4,?5) ON CONFLICT DO NOTHING",
            params![
                source.case_id,
                owner.key.run_id,
                owner.attempt_id,
                id,
                receipt
            ],
        )?;
        Ok(id)
    }

    pub fn record_candidates(&self, owner: &RunOwner) -> DbResult<()> {
        let mut statement = self.conn.prepare(
            "SELECT DISTINCT m.kind,m.native_id,m.id,m.member_json
             FROM storage_run_members r JOIN storage_member_facts m ON m.id=r.member_id
             WHERE r.case_id=?1 AND r.run_id=?2 AND r.attempt_id=?3
               AND NOT EXISTS (
                 SELECT 1 FROM storage_inventory_members link JOIN storage_inventory i
                   ON link.inventory_id=i.sequence
                 JOIN storage_inventory_evidence e ON e.inventory_id=i.sequence
                 WHERE link.member_id=r.member_id AND (i.state IN ('planned','published')
                   OR json_array_length(i.protection)>0
                   OR (i.state='missing' AND json_array_length(i.missing_devices)>0))
                   AND e.receipt_id=r.receipt_id
               )
             ORDER BY m.kind,m.native_id,m.id",
        )?;
        let mut rows = statement.query(params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id
        ])?;
        let mut groups = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let key = (row.get::<_, String>(0)?, row.get::<_, String>(1)?);
            let member: StorageMember = serde_json::from_str(&row.get::<_, String>(3)?)
                .map_err(|error| DbError::System(error.to_string()))?;
            groups
                .entry(key)
                .or_insert_with(Vec::new)
                .push((row.get::<_, String>(2)?, member));
        }
        for ((kind, native_id), group) in groups {
            let (ids, members): (Vec<_>, Vec<_>) = group.into_iter().unzip();
            let inventory = StorageInventory {
                kind,
                native_id,
                members,
                missing_devices: Default::default(),
                protection: Vec::new(),
            };
            self.record_inventory(owner, &inventory, &ids, None, None)?;
        }
        Ok(())
    }

    pub fn record_inventory(
        &self,
        owner: &RunOwner,
        inventory: &StorageInventory,
        ids: &[String],
        publication: Option<&StorageObjectVersion>,
        proposal: Option<&StorageProposal>,
    ) -> DbResult<()> {
        let case = &owner.key.case_id;
        let (object, version, state) = match (publication, proposal) {
            (Some(version), _) => (
                version.storage_object_id.clone(),
                version.id.0.clone(),
                "published",
            ),
            (None, Some(plan)) => (
                candidate_object_id(case, inventory)?,
                plan.id()
                    .map_err(|error| DbError::System(error.to_string()))?,
                "planned",
            ),
            (None, None) => (
                candidate_object_id(case, inventory)?,
                inventory
                    .version_id()
                    .map_err(|error| DbError::System(error.to_string()))?,
                inventory.state(),
            ),
        };
        if ids.is_empty() || ids.len() != inventory.members.len() {
            return Err(DbError::System("missing storage inventory inputs".into()));
        }
        let name = format!("{} {}", inventory.kind, inventory.native_id);
        let created = self.conn.execute(
            "INSERT INTO storage_inventory(case_id,object_id,version_id,published_version,name,state,proposal_json,missing_devices,protection)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(case_id,version_id) DO NOTHING",
            params![case, object, version, publication.map(|item| &item.id.0), name, state,
                proposal.map(serde_json::to_string).transpose().map_err(|e| DbError::System(e.to_string()))?,
                serde_json::to_string(&inventory.missing_devices).map_err(|e| DbError::System(e.to_string()))?,
                serde_json::to_string(&inventory.protection).map_err(|e| DbError::System(e.to_string()))?],
        )?;
        let sequence: i64 = self.conn.query_row(
            "SELECT sequence FROM storage_inventory WHERE case_id=?1 AND version_id=?2 AND object_id=?3",
            params![case, version, object],
            |row| row.get(0),
        )?;
        if created > 0 {
            let mut insert = self.conn.prepare_cached(
                "INSERT INTO storage_inventory_members(inventory_id,ordinal,member_id)
                 VALUES (?1,?2,?3)",
            )?;
            for (ordinal, id) in ids.iter().enumerate() {
                insert.execute(params![sequence, ordinal, id])?;
            }
        }
        self.conn.execute(
            "INSERT INTO storage_inventory_evidence(inventory_id,receipt_id)
             SELECT ?1,r.receipt_id FROM storage_inventory_members m
             JOIN storage_run_members r ON r.member_id=m.member_id
             WHERE m.inventory_id=?1 AND r.case_id=?2 AND r.run_id=?3 AND r.attempt_id=?4
             ON CONFLICT DO NOTHING",
            params![sequence, case, owner.key.run_id, owner.attempt_id],
        )?;
        Ok(())
    }
}

fn candidate_object_id(case: &str, inventory: &StorageInventory) -> DbResult<String> {
    let (adapter, space) = match inventory.kind.as_str() {
        "md_raid" => ("fs-lvm", "mdraid.array_uuid"),
        "lvm_physical_volume" => ("fs-lvm", "lvm.pv_uuid"),
        "volume_group" => ("fs-lvm", "lvm.vg_uuid"),
        "lvm_logical_volume" => ("fs-lvm", "lvm.lv_uuid"),
        "ceph_rbd" => ("ceph-rbd", "ceph-rbd.native_id"),
        "ceph_pool" => ("ceph", "ceph.pool"),
        "btrfs_pool" => ("fs-btrfs", "btrfs.fsid"),
        "ceph" => return Ok(format!("storage:ceph:{case}:{}", inventory.native_id)),
        _ => return Err(DbError::System("invalid storage candidate kind".into())),
    };
    NativeObjectId::new(adapter, space, &inventory.native_id, case)
        .map(|object| object.storage_object_id())
        .map_err(|error| DbError::System(error.to_string()))
}
