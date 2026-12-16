//! Scalar observations for desktop regression tests without raw SQL access.

use persistence_sqlite::{DbError, DbResult};

use crate::repositories::ceph_bluestore_semantic_repo::{
    CephBluestoreSemanticRepo, CephBluestoreSemanticScanRecord,
};
use crate::session::{read_conn, write_conn};
use crate::{SourceReadAccess, SourceWriteSession};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceDatabaseHealth {
    pub integrity_messages: Vec<String>,
    pub foreign_key_violations: Vec<(String, Option<i64>, String, i64)>,
    pub wal_checkpoint: (u32, u64, u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BluestoreSemanticRowCounts {
    pub collection_count: u64,
    pub object_count: u64,
    pub blob_count: u64,
    pub onode_shard_count: u64,
    pub logical_extent_count: u64,
    pub physical_extent_count: u64,
    pub checksum_chunk_count: u64,
    pub shared_blob_count: u64,
    pub shared_ref_extent_count: u64,
}

pub fn completed_timeline_projection_count(
    session: &(impl SourceReadAccess + ?Sized),
) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM timeline_projection_meta
         WHERE projection_key IN ('file_activity_v2', 'timeline_graph_v3') AND status = 'done'",
        [],
        |row| row.get(0),
    )?)
}

pub fn source_database_health(session: &SourceWriteSession) -> DbResult<SourceDatabaseHealth> {
    let connection = write_conn(session);
    let integrity_messages = {
        let mut statement = connection.prepare("PRAGMA integrity_check")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<Vec<String>, _>>()?
    };
    let foreign_key_violations = {
        let mut statement = connection.prepare("PRAGMA foreign_key_check")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let wal_checkpoint = connection.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?;
    Ok(SourceDatabaseHealth {
        integrity_messages,
        foreign_key_violations,
        wal_checkpoint,
    })
}

pub fn bluestore_semantic_scan(
    session: &(impl SourceReadAccess + ?Sized),
    inventory_id: &str,
) -> DbResult<CephBluestoreSemanticScanRecord> {
    CephBluestoreSemanticRepo::new(session)
        .find_scan(inventory_id)?
        .ok_or_else(|| DbError::System("BlueStore semantic scan is missing".into()))
}

pub fn bluestore_semantic_row_counts(
    session: &(impl SourceReadAccess + ?Sized),
    inventory_id: &str,
) -> DbResult<BluestoreSemanticRowCounts> {
    let count = |table: &str| -> DbResult<u64> {
        let query = format!("SELECT COUNT(*) FROM {table} WHERE inventory_id = ?1");
        Ok(read_conn(session).query_row(&query, [inventory_id], |row| row.get(0))?)
    };
    Ok(BluestoreSemanticRowCounts {
        collection_count: count("ceph_bluestore_collections")?,
        object_count: count("ceph_bluestore_objects")?,
        blob_count: count("ceph_bluestore_blobs")?,
        onode_shard_count: count("ceph_bluestore_onode_shards")?,
        logical_extent_count: count("ceph_bluestore_logical_extents")?,
        physical_extent_count: count("ceph_bluestore_physical_extents")?,
        checksum_chunk_count: count("ceph_bluestore_checksum_chunks")?,
        shared_blob_count: count("ceph_bluestore_shared_blobs")?,
        shared_ref_extent_count: count("ceph_bluestore_shared_blob_refs")?,
    })
}
