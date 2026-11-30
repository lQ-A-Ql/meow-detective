use super::{encode_u64, CephRbdLineageAggregate};
use crate::DbResult;
use rusqlite::{params, Connection};

const INSERT: &str = "INSERT INTO ceph_rbd_derived_lineage (
    derived_data_source_id, parent_ceph_scope_id, parent_storage_object_id, image_name, image_id,
    object_prefix, image_size, object_order, features, stripe_unit, stripe_count, data_pool_id,
    scope_identity, operation_features, has_parent, snapshot_id, encrypted,
    expected_replica_count, replica_policy_fingerprint
) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)";
const UPDATE: &str = " ON CONFLICT(derived_data_source_id) DO UPDATE SET
    parent_ceph_scope_id=excluded.parent_ceph_scope_id,
    parent_storage_object_id=excluded.parent_storage_object_id,
    image_name=excluded.image_name, image_id=excluded.image_id, object_prefix=excluded.object_prefix,
    image_size=excluded.image_size, object_order=excluded.object_order, features=excluded.features,
    stripe_unit=excluded.stripe_unit, stripe_count=excluded.stripe_count, data_pool_id=excluded.data_pool_id,
    scope_identity=excluded.scope_identity, operation_features=excluded.operation_features,
    has_parent=excluded.has_parent, snapshot_id=excluded.snapshot_id, encrypted=excluded.encrypted,
    expected_replica_count=excluded.expected_replica_count,
    replica_policy_fingerprint=excluded.replica_policy_fingerprint";

pub(super) fn write_aggregate(
    conn: &Connection,
    aggregate: &CephRbdLineageAggregate,
    replace: bool,
) -> DbResult<()> {
    let lineage = &aggregate.lineage;
    let query = if replace {
        format!("{INSERT}{UPDATE}")
    } else {
        INSERT.to_owned()
    };
    conn.execute(
        &query,
        params![
            lineage.derived_data_source_id,
            lineage.parent_ceph_scope_id,
            lineage.parent_storage_object_id,
            lineage.image_name,
            lineage.image_id,
            lineage.object_prefix,
            lineage.image_size,
            lineage.object_order,
            encode_u64(lineage.features),
            lineage.stripe_unit,
            lineage.stripe_count,
            lineage.data_pool_id,
            lineage.scope_identity,
            encode_u64(lineage.operation_features),
            lineage.has_parent,
            lineage.snapshot_id.map(encode_u64),
            lineage.encrypted,
            lineage.expected_replica_count,
            lineage.replica_policy_fingerprint,
        ],
    )?;
    let mut statement = conn.prepare_cached(
        "INSERT INTO ceph_rbd_derived_replicas (
        derived_data_source_id, ordinal, source_data_source_id, inventory_id, osd_id
    ) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for replica in &aggregate.replicas {
        statement.execute(params![
            lineage.derived_data_source_id,
            replica.ordinal,
            replica.source_data_source_id,
            replica.inventory_id,
            replica.osd_id
        ])?;
    }
    Ok(())
}

pub(super) fn retire_previous_parent(conn: &Connection, object: &str) -> DbResult<()> {
    conn.execute(
        "DELETE FROM storage_objects WHERE id=?1
        AND NOT EXISTS(SELECT 1 FROM storage_object_versions WHERE storage_object_id=?1)
        AND NOT EXISTS(SELECT 1 FROM ceph_rbd_derived_lineage WHERE parent_storage_object_id=?1)
        AND NOT EXISTS(SELECT 1 FROM ceph_fs_derived_lineage WHERE parent_storage_object_id=?1)",
        [object],
    )?;
    Ok(())
}
