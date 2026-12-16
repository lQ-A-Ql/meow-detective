//! Case records required by the CephFS derived-lineage repository contracts.

use crate::{session::write_conn, CaseWriteAccess, DbResult};
use rusqlite::params;

/// Seed a Ceph scope, four candidate OSDs, and the derived filesystem's storage parent.
pub fn seed_lineage_case(
    session: &(impl CaseWriteAccess + ?Sized),
    scope_id: &str,
    derived_source_id: &str,
    storage_object_id: &str,
) -> DbResult<()> {
    let conn = write_conn(session);
    conn.execute("INSERT INTO cases (id, name) VALUES ('case-1', 'PVE')", [])?;
    conn.execute(
        "INSERT INTO linux_topology_scopes (
            id, case_id, scope_kind, name, identity_state, status,
            evidence_completeness, diagnostics_json
         ) VALUES (?1, 'case-1', 'ceph', 'Ceph', 'unproven', 'ready', 'complete', '[]')",
        [scope_id],
    )?;
    for source_id in [derived_source_id, "osd-0", "osd-1", "osd-2", "osd-3"] {
        let derived = source_id == derived_source_id;
        conn.execute(
            "INSERT INTO data_sources (
                id, case_id, name, kind, source_path, platform, import_state
             ) VALUES (?1, 'case-1', ?1, ?2, '', 'linux', 'ready')",
            params![source_id, if derived { "ceph_fs" } else { "e01" }],
        )?;
        if !derived {
            conn.execute(
                "INSERT INTO linux_topology_memberships (
                    scope_id, data_source_id, role, member_index, confidence, provenance_json
                 ) VALUES (?1, ?2, 'storage_node', 0, 'candidate', '{}')",
                params![scope_id, source_id],
            )?;
        }
    }
    conn.execute(
        "INSERT INTO storage_objects (id, case_id, object_kind, name, identity_state, status)
         VALUES (?1, 'case-1', 'ceph_fs', 'cephfs', 'candidate', 'ready')",
        [storage_object_id],
    )?;
    Ok(())
}

/// Delete only the registered derived source to exercise its foreign-key lineage cascade.
pub fn remove_derived_source(
    session: &(impl CaseWriteAccess + ?Sized),
    derived_source_id: &str,
) -> DbResult<()> {
    write_conn(session).execute(
        "DELETE FROM data_sources WHERE id = ?1",
        [derived_source_id],
    )?;
    Ok(())
}
