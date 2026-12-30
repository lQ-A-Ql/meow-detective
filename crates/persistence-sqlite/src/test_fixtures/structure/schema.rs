use crate::{CaseReadAccess, CaseWriteAccess, DbResult};

pub fn foreign_key_violation_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM pragma_foreign_key_check",
        [],
        |row| row.get(0),
    )?)
}

pub fn delete_projection_import_set(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("DELETE FROM linux_import_sets WHERE id='set'", [])?;
    Ok(())
}

pub fn insert_nested_range(
    session: &(impl CaseWriteAccess + ?Sized),
    offset: i64,
    length: i64,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "INSERT INTO nested_evidence_lineage(
             parent_data_source_id,nested_file_path,parent_file_id,derived_data_source_id,
             offset,length,probe_kind
         ) VALUES ('parent','disk.vhd',NULL,NULL,?1,?2,'vhd-fixed-range')",
        [offset, length],
    )?;
    Ok(())
}
