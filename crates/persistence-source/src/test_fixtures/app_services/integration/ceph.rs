//! Named source-side Ceph corruption and schema fixtures.

use crate::{SourceReadAccess, SourceWriteAccess};
use persistence_sqlite::DbResult;
use rusqlite::params;

pub fn journal_payload_column_counts(session: &impl SourceReadAccess) -> DbResult<(u64, u64)> {
    let conn = crate::session::read_conn(session);
    Ok((conn.query_row("SELECT COUNT(*) FROM pragma_table_info('ceph_fs_journal_events') WHERE lower(name) LIKE '%raw%' OR lower(name) LIKE '%payload_bytes%'", [], |row| row.get(0))?, conn.query_row("SELECT COUNT(*) FROM pragma_table_info('ceph_fs_journal_events') WHERE upper(type)='BLOB'", [], |row| row.get(0))?))
}

pub fn increment_metadata_object_count(
    session: &impl SourceWriteAccess,
    filesystem: &str,
    inventory: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute("UPDATE ceph_fs_metadata_inventories SET object_count=object_count+1 WHERE filesystem_identity=?1 AND inventory_id=?2", params![filesystem, inventory])?;
    Ok(())
}

pub fn replace_metadata_semantic_digest(
    session: &impl SourceWriteAccess,
    filesystem: &str,
    inventory: &str,
    digest: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute("UPDATE ceph_fs_metadata_inventories SET source_semantic_sha256=?1 WHERE filesystem_identity=?2 AND inventory_id=?3", params![digest, filesystem, inventory])?;
    Ok(())
}

pub fn replace_namespace_assembly_digest(
    session: &impl SourceWriteAccess,
    source: &str,
    digest: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE ceph_fs_namespace_assemblies SET assembly_sha256=?1 WHERE data_source_id=?2",
        params![digest, source],
    )?;
    Ok(())
}

pub fn downgrade_namespace_capability(
    session: &impl SourceWriteAccess,
    source: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute("UPDATE ceph_fs_source_capabilities SET capability='metadata-browseable' WHERE data_source_id=?1", [source])?;
    Ok(())
}

pub fn replace_dentry_parent(
    session: &impl SourceWriteAccess,
    entry: &str,
    parent: u64,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE ceph_fs_dentries SET parent_inode=?1 WHERE entry_id=?2",
        params![parent, entry],
    )?;
    Ok(())
}

pub fn registered_source_count(session: &impl SourceReadAccess) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM data_sources",
        [],
        |row| row.get(0),
    )?)
}

pub fn reject_carving_graph_nodes(session: &impl SourceWriteAccess) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch("CREATE TRIGGER reject_carving_node BEFORE INSERT ON graph_nodes BEGIN SELECT RAISE(FAIL,'rejected graph write'); END;")?;
    Ok(())
}

pub fn graph_node_count(session: &impl SourceReadAccess) -> DbResult<u32> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM graph_nodes",
        [],
        |row| row.get(0),
    )?)
}
