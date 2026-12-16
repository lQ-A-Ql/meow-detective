use rusqlite::Connection;

fn open_in_memory() -> persistence_sqlite::DbResult<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(conn)
}

#[path = "support/ceph_inventory.rs"]
mod support;

#[path = "repos/ceph_bluefs_repo.rs"]
mod ceph_bluefs_repo;

#[path = "repos/ceph_bluestore_omap_repo.rs"]
mod ceph_bluestore_omap_repo;

#[path = "repos/ceph_bluestore_semantic_repo.rs"]
mod ceph_bluestore_semantic_repo;

#[path = "repos/ceph_osd_repo.rs"]
mod ceph_osd_repo;

#[path = "repos/ceph_osd_device_binding_repo.rs"]
mod ceph_osd_device_binding_repo;

#[path = "repos/ceph_rocksdb_repo.rs"]
mod ceph_rocksdb_repo;

#[path = "repos/ceph_rocksdb_sst_repo.rs"]
mod ceph_rocksdb_sst_repo;

#[path = "repos/ceph_rocksdb_latest_state_repo.rs"]
mod ceph_rocksdb_latest_state_repo;

#[path = "repos/ceph_rocksdb_wal_repo.rs"]
mod ceph_rocksdb_wal_repo;

#[path = "repos/ceph_fs_metadata_inventory_repo.rs"]
mod ceph_fs_metadata_inventory_repo;

#[path = "repos/ceph_fs_journal_repo.rs"]
mod ceph_fs_journal_repo;

#[path = "repos/ceph_fs_assembly_capability_repo.rs"]
mod ceph_fs_assembly_capability_repo;
