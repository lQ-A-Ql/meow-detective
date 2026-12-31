use rusqlite::params;
#[cfg(feature = "test-fixtures")]
use rusqlite::OptionalExtension;

use super::LinuxImportSetRepo;
use crate::connection::DbResult;

const BINDINGS: &str = "SELECT member.member_index,source.id FROM linux_import_set_members member
    JOIN linux_import_sets batch ON batch.id=member.import_set_id
    JOIN data_sources source ON source.id=member.data_source_id AND source.case_id=batch.case_id
    WHERE batch.case_id=?1 AND member.import_set_id=?2";

impl<M: crate::CaseAccessMode> LinuxImportSetRepo<'_, M> {
    pub fn ready_member_sources(
        &self,
        case_id: &str,
        import_set_id: &str,
    ) -> DbResult<Vec<(u32, String)>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "{BINDINGS} AND member.import_state IN ('ready','ready_metadata')
             AND source.import_state IN ('ready','ready_metadata') ORDER BY member.member_index"
        ))?;
        let rows = statement.query_map(params![case_id, import_set_id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    #[cfg(feature = "test-fixtures")]
    pub fn find_member_source_id(
        &self,
        case_id: &str,
        import_set_id: &str,
        member_index: u32,
    ) -> DbResult<Option<String>> {
        self.conn
            .query_row(
                &format!("{BINDINGS} AND member.member_index=?3"),
                params![case_id, import_set_id, member_index],
                |row| row.get(1),
            )
            .optional()
            .map_err(Into::into)
    }
}
