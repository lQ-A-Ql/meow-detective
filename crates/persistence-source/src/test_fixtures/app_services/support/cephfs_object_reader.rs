//! Deterministic control-plane inventory for Ceph object reader tests.
use crate::{
    repositories::ceph_rocksdb_latest_state_repo::{
        CephRocksdbLatestStateRecord, CephRocksdbLatestStateRepo,
    },
    SourceWriteAccess,
};
use rusqlite::params;

pub fn seed_object_reader_control_plane(
    session: &(impl SourceWriteAccess + ?Sized),
    source: &str,
    inventory: &str,
    device_size: u64,
    latest: &[CephRocksdbLatestStateRecord],
) {
    let conn = crate::session::write_conn(session);
    conn.execute(
        "INSERT INTO data_sources (
            id, case_id, name, kind, source_path, imported_at
         ) VALUES (?1, 'case-1', ?1, 'e01', ?1, '2026-07-19T00:00:00Z')",
        [source],
    )
    .expect("insert data source");
    conn.execute(
        "INSERT INTO ceph_osd_inventory (
            id, data_source_id, osd_uuid, device_role, device_size,
            birth_time_seconds, birth_time_nanoseconds, description, is_multi,
            valid_label_count, label_health, osd_key_present, sanitized_metadata_json
         ) VALUES (?1, ?2, ?1, 'block', ?3, 1, 0, 'BlueStore OSD', 1,
                   1, 'singleReplica', 1, '{}')",
        params![inventory, source, device_size],
    )
    .expect("insert OSD inventory");
    conn.execute(
        "INSERT INTO ceph_bluefs_superblocks (
            inventory_id, data_source_id, bluefs_uuid, osd_uuid, sequence,
            block_size, crc32c, struct_version, struct_compat_version, log_inode,
            log_size, log_mtime_seconds, log_mtime_nanoseconds, log_encoding,
            log_content_size, shared_bdev, dedicated_db, dedicated_wal
         ) VALUES (?1, ?2, ?1, ?1, 10, 4096, 1, 2, 1, 1, 4096, 1, 0, 0,
                   4096, 1, 0, 0)",
        [inventory, source],
    )
    .expect("insert BlueFS superblock");
    conn.execute(
        "INSERT INTO ceph_bluefs_replays (
            inventory_id, transaction_count, first_sequence, final_sequence,
            logical_bytes, stop_reason
         ) VALUES (?1, 1, 1, 10, 4096, 'invalidTail')",
        [inventory],
    )
    .expect("insert BlueFS replay");
    conn.execute(
        "INSERT INTO ceph_rocksdb_manifests (
            inventory_id, data_source_id, active_manifest_path, manifest_file_number,
            manifest_file_size, logical_edit_count, comparator_name, last_sequence,
            next_file_number, log_number, prev_log_number, max_column_family_id
         ) VALUES (?1, ?2, 'db/MANIFEST-000143', 143, 4096, 10,
                   'leveldb.BytewiseComparator', 100, 150, 142, 0, 0)",
        [inventory, source],
    )
    .expect("insert RocksDB manifest");
    conn.execute(
        "INSERT INTO ceph_rocksdb_column_families (
            inventory_id, column_family_id, name, comparator_name, dropped, log_number
         ) VALUES (?1, 0, 'default', 'leveldb.BytewiseComparator', 0, 142)",
        [inventory],
    )
    .expect("insert RocksDB column family");
    CephRocksdbLatestStateRepo::new(session)
        .replace_for_inventory(inventory, latest)
        .expect("persist RocksDB latest state");
}
