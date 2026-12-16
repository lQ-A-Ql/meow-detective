//! Native CephFS namespace locator projection queries.
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub fn namespace_locator_payloads(
    source: &(impl crate::SourceReadAccess + ?Sized),
    source_id: &str,
    cancel: &std::sync::atomic::AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<BTreeMap<String, Map<String, Value>>, persistence_sqlite::DbError> {
    let mut statement = crate::session::read_conn(source).prepare(
        "SELECT manifest.filesystem_identity, manifest.filesystem_id, manifest.fsmap_epoch,
                manifest.projection_sha256, manifest.schema_version, manifest.decoder_profile,
                dentry.entry_id, dentry.child_inode, dentry.entry_kind, inode.size,
                layout.stripe_unit, layout.stripe_count, layout.object_size, layout.pool_id,
                layout.pool_namespace, layout.inline_data, sparse.offset, sparse.length,
                sparse.evidence_sha256, sparse.proof_sha256
         FROM ceph_fs_namespace_manifests AS manifest
         JOIN ceph_fs_dentries AS dentry
           ON dentry.filesystem_identity = manifest.filesystem_identity
          AND dentry.data_source_id = manifest.data_source_id
         JOIN ceph_fs_inodes AS inode
           ON inode.filesystem_identity = dentry.filesystem_identity
          AND inode.data_source_id = dentry.data_source_id
          AND inode.inode = dentry.child_inode
         JOIN ceph_fs_file_layouts AS layout
           ON layout.filesystem_identity = inode.filesystem_identity
          AND layout.data_source_id = inode.data_source_id
          AND layout.inode = inode.inode
         LEFT JOIN ceph_fs_sparse_extents AS sparse
           ON sparse.filesystem_identity = layout.filesystem_identity
          AND sparse.data_source_id = layout.data_source_id
          AND sparse.inode = layout.inode
         WHERE manifest.data_source_id = ?1
           AND manifest.completeness = 'closed'
           AND manifest.published = 1
         ORDER BY dentry.entry_id ASC, sparse.offset ASC",
    )?;
    let mut payloads = BTreeMap::<String, Map<String, Value>>::new();
    let rows = statement.query_map([source_id], locator_row)?;
    for row in rows {
        check_active(cancel, deadline_unix_ms)?;
        let (entry_id, payload, sparse) = row?;
        let payload = payload
            .as_object()
            .cloned()
            .ok_or(persistence_sqlite::DbError::System(
                "namespace locator payload is invalid".into(),
            ))?;
        let target = payloads.entry(entry_id).or_insert_with(|| payload);
        if let Some(sparse) = sparse {
            target
                .get_mut("sparse_extents")
                .and_then(Value::as_array_mut)
                .ok_or(persistence_sqlite::DbError::System(
                    "namespace locator payload is invalid".into(),
                ))?
                .push(sparse);
        }
    }
    Ok(payloads)
}

fn check_active(
    cancel: &std::sync::atomic::AtomicBool,
    deadline: Option<u64>,
) -> persistence_sqlite::DbResult<()> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err(persistence_sqlite::DbError::ReadCancelled);
    }
    if let Some(deadline) = deadline {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        if now.as_millis() >= u128::from(deadline) {
            return Err(persistence_sqlite::DbError::ReadTimedOut);
        }
    }
    Ok(())
}

fn locator_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, Value, Option<Value>)> {
    let entry_id: String = row.get(6)?;
    let payload = serde_json::json!({
        "filesystem_identity": row.get::<_, String>(0)?,
        "filesystem_id": row.get::<_, i64>(1)?,
        "fsmap_epoch": row.get::<_, i64>(2)?,
        "projection_sha256": row.get::<_, String>(3)?,
        "schema_version": row.get::<_, i64>(4)?,
        "decoder_profile": row.get::<_, String>(5)?,
        "entry_id": entry_id,
        "inode": row.get::<_, i64>(7)?,
        "entry_kind": row.get::<_, String>(8)?,
        "size": row.get::<_, i64>(9)?,
        "stripe_unit": row.get::<_, i64>(10)?,
        "stripe_count": row.get::<_, i64>(11)?,
        "object_size": row.get::<_, i64>(12)?,
        "pool_id": row.get::<_, i64>(13)?,
        "pool_namespace": row.get::<_, String>(14)?,
        "inline_data_hex": row.get::<_, Option<Vec<u8>>>(15)?.map(hex::encode),
        "sparse_extents": Vec::<Value>::new(),
    });
    let sparse = match row.get::<_, Option<i64>>(16)? {
        Some(offset) => Some(serde_json::json!({
            "offset": offset,
            "length": row.get::<_, i64>(17)?,
            "evidence_sha256": row.get::<_, String>(18)?,
            "proof_sha256": row.get::<_, String>(19)?,
        })),
        None => None,
    };
    Ok((entry_id, payload, sparse))
}
