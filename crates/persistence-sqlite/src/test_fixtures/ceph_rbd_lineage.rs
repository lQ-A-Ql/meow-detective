//! Semantic case-store fixtures for RBD lineage repository contracts.

use crate::{session::write_conn, CaseWriteSession, CaseWriteTx, DbResult};

/// Seed the RBD parent scope, proven replica sources, and storage object.
pub fn seed_rbd_lineage(
    session: &CaseWriteSession,
    derived_source_id: &str,
    scope_id: &str,
) -> DbResult<()> {
    let conn = write_conn(session);
    conn.execute(
        "INSERT INTO linux_topology_scopes (
            id, case_id, scope_kind, name, status, evidence_completeness
         ) VALUES (?1, 'case-1', 'ceph', 'Ceph', 'ready', 'complete')",
        [scope_id],
    )?;
    for source_id in [
        derived_source_id,
        "source-osd-0",
        "source-osd-1",
        "source-osd-2",
    ] {
        super::insert_source(
            session,
            "case-1",
            source_id,
            source_id,
            if source_id == derived_source_id {
                "ceph_rbd"
            } else {
                "e01"
            },
            "",
        )?;
        conn.execute(
            "UPDATE data_sources SET platform = 'linux', import_state = 'ready' WHERE id = ?1",
            [source_id],
        )?;
    }
    for (index, source_id) in ["source-osd-0", "source-osd-1", "source-osd-2"]
        .into_iter()
        .enumerate()
    {
        conn.execute(
            "INSERT INTO linux_topology_memberships (
                scope_id, data_source_id, role, member_index, confidence, provenance_json
             ) VALUES (?1, ?2, 'storage_node', ?3, 'proven', '{}')",
            rusqlite::params![scope_id, source_id, index as i64],
        )?;
    }
    conn.execute(
        "INSERT INTO storage_objects (id, case_id, object_kind, name, identity_state, status)
         VALUES ('storage:rbd:derived-vm-100', 'case-1', 'ceph_rbd', 'vm-100-disk-0', 'candidate', 'ready')",
        [],
    )?;
    Ok(())
}

/// Add the replacement RBD parent used to check retirement of the original object.
pub fn insert_replacement_rbd_parent(session: &CaseWriteSession) -> DbResult<()> {
    write_conn(session).execute(
        "INSERT INTO storage_objects(id,case_id,object_kind,name,identity_state,status)
         VALUES('replacement-object','case-1','ceph_rbd','replacement','candidate','ready')",
        [],
    )?;
    Ok(())
}

/// Rename the pending RBD image without committing the caller's publication.
pub fn set_pending_rbd_image_name(
    transaction: &CaseWriteTx<'_>,
    derived_source_id: &str,
    name: &str,
) -> DbResult<()> {
    write_conn(transaction).execute(
        "UPDATE ceph_rbd_derived_lineage SET image_name = ?2 WHERE derived_data_source_id = ?1",
        [derived_source_id, name],
    )?;
    Ok(())
}

/// Remove one pending replica so aggregate validation can reject an incomplete publication.
pub fn remove_pending_rbd_replica(
    transaction: &CaseWriteTx<'_>,
    derived_source_id: &str,
    ordinal: u32,
) -> DbResult<()> {
    write_conn(transaction).execute(
        "DELETE FROM ceph_rbd_derived_replicas
         WHERE derived_data_source_id = ?1 AND ordinal = ?2",
        rusqlite::params![derived_source_id, ordinal],
    )?;
    Ok(())
}
