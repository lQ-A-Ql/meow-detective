//! Semantic Ceph source fixtures for app-service integration coverage.
use crate::SourceWriteAccess;
use rusqlite::params;

pub fn insert_journal_object(
    session: &(impl SourceWriteAccess + ?Sized),
    inventory_id: &str,
    identity: &str,
    name: &[u8],
) {
    let conn = crate::session::write_conn(session);
    conn.execute(
        "INSERT INTO ceph_bluestore_objects (
            inventory_id, object_identity_sha256, decoded_shard, decoded_pool,
            decoded_hash, decoded_bitwise_hash, object_namespace, object_key,
            object_name, snap_hex, generation_hex, onode_denc_version, nid, size,
            flags_raw, flag_omap, flag_pgmeta_omap, flag_per_pool_omap,
            flag_per_pg_omap, flags_unknown_bits, attribute_count,
            attribute_value_bytes, attributes_sha256, expected_object_size,
            expected_write_size, allocation_hint_flags, zone_ref_count,
            extent_storage, spanning_blob_version, declared_spanning_blob_count,
            decode_status, deferred_reason, onode_shard_count, blob_count,
            logical_extent_count, physical_extent_count
         ) VALUES (
            ?1, ?2, -1, 7, 1, 2147483648, X'', NULL, ?3,
            'fffffffffffffffe', '0000000000000000', 1, 1, 65536,
            0, 0, 0, 0, 0, 0, 0, 0, ?4, 65536, 65536, 0, 0,
            'inline', 0, 0, 'parsed', NULL, 0, 0, 0, 0
         )",
        params![inventory_id, identity, name, "e".repeat(64)],
    )
    .expect("insert BlueStore object");
}

pub fn seed_journal_source_chain(
    session: &(impl SourceWriteAccess + ?Sized),
    source_id: &str,
    inventory_id: &str,
) {
    let conn = crate::session::write_conn(session);
    conn.execute(
        "INSERT INTO data_sources (
            id, case_id, name, kind, source_path, imported_at
         ) VALUES (?1, 'case-1', ?1, 'e01', ?1, '2026-07-19T00:00:00Z')",
        [source_id],
    )
    .expect("insert data source");
    conn.execute(
        "INSERT INTO ceph_osd_inventory (
            id, data_source_id, osd_uuid, device_role, device_size,
            birth_time_seconds, birth_time_nanoseconds, description, is_multi,
            valid_label_count, label_health, osd_key_present, sanitized_metadata_json
         ) VALUES (?1, ?2, ?1, 'block', 1048576, 1, 0, 'BlueStore OSD', 1,
                   1, 'singleReplica', 1, '{}')",
        params![inventory_id, source_id],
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
        params![inventory_id, source_id],
    )
    .expect("insert BlueFS superblock");
    conn.execute(
        "INSERT INTO ceph_bluefs_replays (
            inventory_id, transaction_count, first_sequence, final_sequence,
            logical_bytes, stop_reason
         ) VALUES (?1, 1, 1, 10, 4096, 'invalidTail')",
        [inventory_id],
    )
    .expect("insert BlueFS replay");
    conn.execute(
        "INSERT INTO ceph_rocksdb_manifests (
            inventory_id, data_source_id, active_manifest_path, manifest_file_number,
            manifest_file_size, logical_edit_count, comparator_name, last_sequence,
            next_file_number, log_number, prev_log_number, max_column_family_id
         ) VALUES (?1, ?2, 'db/MANIFEST-000143', 143, 4096, 10,
                   'leveldb.BytewiseComparator', 100, 150, 142, 0, 0)",
        params![inventory_id, source_id],
    )
    .expect("insert RocksDB manifest");
    conn.execute(
        "INSERT INTO ceph_bluestore_semantic_scans (
            inventory_id, schema_version, decode_profile, sharding_sha256,
            latest_state_sha256, semantic_sha256,
            s_latest_count, s_decoded_count, s_deferred_count,
            c_latest_count, c_decoded_count, c_deferred_count,
            o_latest_count, o_decoded_count, o_deferred_count,
            x_latest_count, x_decoded_count, x_deferred_count,
            collection_count, object_count, blob_count, onode_shard_count,
            logical_extent_count, physical_extent_count, checksum_chunk_count,
            shared_blob_count, shared_ref_extent_count, profile_complete
         ) VALUES (?1, 1, 'scox-v1', ?2, ?3, ?4,
                   0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                   0, 3, 0, 0, 0, 0, 0, 0, 0, 1)",
        params![inventory_id, "a".repeat(64), "b".repeat(64), "c".repeat(64)],
    )
    .expect("insert semantic scan");
}
