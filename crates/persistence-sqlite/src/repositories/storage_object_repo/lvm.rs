use super::{params, DbResult, StorageObjectRepo};

pub struct LvmMember {
    pub source: String,
    pub parent: String,
    pub pv_id: String,
    pub pv_uuid: String,
    pub vg_id: String,
    pub vg_name: String,
    pub lv_id: String,
    pub lv_name: String,
}

impl<M: crate::CaseAccessMode> StorageObjectRepo<'_, M> {
    pub fn bind_lvm_member(
        &self,
        version: &str,
        parent: &str,
        pv_id: &str,
        pv_uuid: &str,
        vg_id: &str,
        vg_name: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO storage_lvm_members(version_id,parent_id,pv_id,pv_uuid,vg_id,vg_name)
             VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(version_id,parent_id,pv_id) DO UPDATE SET
                 pv_uuid=excluded.pv_uuid,vg_id=excluded.vg_id,vg_name=excluded.vg_name
             WHERE pv_uuid<>excluded.pv_uuid OR vg_id<>excluded.vg_id OR vg_name<>excluded.vg_name",
            params![version, parent, pv_id, pv_uuid, vg_id, vg_name],
        )?;
        Ok(())
    }

    pub fn lvm_members(&self, case: &str) -> DbResult<Vec<LvmMember>> {
        let mut query = self.conn.prepare(
            "SELECT p.source_id,m.parent_id,m.pv_id,m.pv_uuid,m.vg_id,m.vg_name,o.id,o.name
             FROM storage_objects o JOIN storage_object_versions v ON v.storage_object_id=o.id
             JOIN storage_version_publications p ON p.version_id=v.id
             JOIN storage_lvm_members m ON m.version_id=v.id
             JOIN structure_view_inputs i ON i.derived_source_id=p.source_id AND i.parent_source_id=m.parent_id
             JOIN data_sources parent ON parent.id=m.parent_id AND parent.case_id=o.case_id
             WHERE o.case_id=?1 AND i.state='BOUND' AND i.parent_revision=(
               SELECT MAX(revision) FROM source_revisions WHERE source_id=m.parent_id
             ) ORDER BY p.source_id,m.pv_id",
        )?;
        let rows = query.query_map([case], |row| {
            Ok(LvmMember {
                source: row.get(0)?,
                parent: row.get(1)?,
                pv_id: row.get(2)?,
                pv_uuid: row.get(3)?,
                vg_id: row.get(4)?,
                vg_name: row.get(5)?,
                lv_id: row.get(6)?,
                lv_name: row.get(7)?,
            })
        })?;
        rows.collect::<Result<_, _>>().map_err(Into::into)
    }
}
