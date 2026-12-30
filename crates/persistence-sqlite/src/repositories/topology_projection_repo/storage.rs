use domain::investigation::StorageReference;
use rusqlite::params;

use super::TopologyProjectionRepo;
use crate::{CaseAccessMode, DbResult};

impl<M: CaseAccessMode> TopologyProjectionRepo<'_, M> {
    pub(super) fn storage_versions(
        &self,
        case: &str,
        reference: &StorageReference,
    ) -> DbResult<Vec<String>> {
        let mut query = self.conn.prepare_cached(
            "SELECT DISTINCT v.id FROM storage_object_versions v
             JOIN storage_version_publications p ON p.version_id=v.id
             JOIN storage_inventory i ON i.case_id=v.case_id AND i.version_id=v.id
             JOIN data_sources d ON d.id=p.source_id AND d.case_id=v.case_id
             JOIN storage_objects o ON o.id=v.storage_object_id
             LEFT JOIN ceph_rbd_derived_lineage r ON r.derived_data_source_id=d.id
             LEFT JOIN ceph_fs_derived_lineage f ON f.derived_data_source_id=d.id
             WHERE v.case_id=?1 AND v.version_kind='derived_output' AND d.import_state='ready'
               AND v.consistency<>'historical'
               AND NOT EXISTS (SELECT 1 FROM storage_invalid_views bad
                   WHERE bad.case_id=?1 AND bad.source_id=d.id)
               AND NOT EXISTS(SELECT 1 FROM storage_mapping_conflicts c WHERE c.id=v.id)
               AND CASE ?2
                 WHEN 'source' THEN d.id=?3
                 WHEN 'lv' THEN o.object_kind='logical_volume'
                    AND replace(json_extract(o.provenance_json,'$.vgUuid'),'-','')=replace(?3,'-','')
                    AND replace(json_extract(o.provenance_json,'$.lvUuid'),'-','')=replace(?4,'-','')
                 WHEN 'cephfs' THEN f.cluster_identity=?3 AND f.filesystem_name=?4
                 WHEN 'rbd' THEN (?5 IS NULL OR r.data_pool_id=?5) AND r.image_name=?4 AND r.snapshot_id IS NULL
                    AND EXISTS(SELECT 1 FROM ceph_rbd_derived_replicas a
                      WHERE a.derived_data_source_id=d.id)
                    AND NOT EXISTS(SELECT 1 FROM ceph_rbd_derived_replicas a
                      WHERE a.derived_data_source_id=d.id AND NOT EXISTS(
                        SELECT 1 FROM storage_member_facts m JOIN structure_view_inputs i
                          ON i.parent_source_id=m.source_id AND i.parent_revision=m.revision
                        WHERE i.derived_source_id=d.id AND m.case_id=?1 AND m.kind='ceph'
                          AND m.native_id=?3 AND m.source_id=a.source_data_source_id
                          AND json_extract(m.member_json,'$.slot')=a.osd_id
                          AND json_extract(m.member_json,'$.nativeVersion')=a.inventory_id))
               END ORDER BY v.id",
        )?;
        let (kind, id, name, pool) = match reference {
            StorageReference::PublishedSource { id } => ("source", id.as_str(), "", None),
            StorageReference::LogicalVolume { vg, lv } => ("lv", vg.as_str(), lv.as_str(), None),
            StorageReference::CephFs { fsid, name } => {
                ("cephfs", fsid.as_str(), name.as_str(), None)
            }
            StorageReference::Rbd { fsid, pool, image } => {
                ("rbd", fsid.as_str(), image.as_str(), *pool)
            }
        };
        let rows = query.query_map(params![case, kind, id, name, pool], |row| row.get(0))?;
        rows.collect::<Result<_, _>>().map_err(Into::into)
    }
}
