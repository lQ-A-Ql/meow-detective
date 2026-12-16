use crate::connection::DbResult;
use rusqlite::{params, Connection, OptionalExtension};

mod member_source;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxImportSetRecord {
    pub id: String,
    pub case_id: String,
    pub name: String,
    pub root_path: String,
    pub import_state: String,
    pub member_count: u32,
    pub ready_count: u32,
    pub failed_count: u32,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxImportSetMemberRecord {
    pub import_set_id: String,
    pub member_index: u32,
    pub source_path: String,
    pub source_kind: String,
    pub data_source_id: Option<String>,
    pub import_state: String,
    pub last_error: Option<String>,
}

pub struct LinuxImportSetRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> LinuxImportSetRepo<'a, M> {
    pub fn identity(&self, id: &str) -> DbResult<Option<(String, u32)>> {
        self.conn
            .query_row(
                "SELECT case_id,member_count FROM linux_import_sets WHERE id=?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn topology_members(&self, case_id: &str, source_id: &str) -> DbResult<Vec<(String, u32)>> {
        let mut statement = self.conn.prepare(
            "SELECT member.import_set_id,member.member_index FROM linux_import_set_members AS member
             JOIN linux_import_sets AS import_set ON import_set.id=member.import_set_id
             WHERE import_set.case_id=?1 AND member.data_source_id=?2 ORDER BY member.import_set_id,member.member_index",
        )?;
        let rows = statement.query_map(params![case_id, source_id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn insert(&self, record: &LinuxImportSetRecord) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO linux_import_sets (
                id, case_id, name, root_path, import_state, member_count,
                ready_count, failed_count, last_error
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                record.id,
                record.case_id,
                record.name,
                record.root_path,
                record.import_state,
                record.member_count,
                record.ready_count,
                record.failed_count,
                record.last_error,
            ],
        )?;
        Ok(())
    }

    pub fn insert_member(&self, record: &LinuxImportSetMemberRecord) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO linux_import_set_members (
                import_set_id, member_index, source_path, source_kind,
                data_source_id, import_state, last_error
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                record.import_set_id,
                record.member_index,
                record.source_path,
                record.source_kind,
                record.data_source_id,
                record.import_state,
                record.last_error,
            ],
        )?;
        Ok(())
    }

    pub fn bind_member_source(
        &self,
        case_id: &str,
        member: &domain::structure::StructureImportSetMember,
        data_source_id: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let affected = self.conn.execute(
            "UPDATE linux_import_set_members
             SET data_source_id = ?1,
                 import_state = CASE WHEN data_source_id IS NULL THEN 'importing' ELSE import_state END
             WHERE import_set_id = ?2 AND member_index = ?3
               AND (data_source_id IS NULL OR data_source_id = ?1)
               AND EXISTS(
                   SELECT 1 FROM linux_import_sets AS import_set
                   JOIN data_sources AS source ON source.case_id = import_set.case_id
                   WHERE import_set.id = ?2 AND import_set.case_id = ?4
                     AND import_set.member_count = ?5 AND source.id = ?1
                     AND source.source_path = linux_import_set_members.source_path
                     AND source.kind = linux_import_set_members.source_kind
               )",
            params![data_source_id, member.id, member.index, case_id, member.count],
        )?;
        if affected != 1 {
            return Err(crate::connection::DbError::System(
                "authorized import-set member differs from its registered source".into(),
            ));
        }
        Ok(())
    }

    pub fn update_state(
        &self,
        import_set_id: &str,
        import_state: &str,
        ready_count: u32,
        failed_count: u32,
        last_error: Option<&str>,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let affected = self.conn.execute(
            "UPDATE linux_import_sets
             SET import_state = ?1, ready_count = ?2, failed_count = ?3,
                 last_error = ?4, updated_at = datetime('now')
             WHERE id = ?5",
            params![
                import_state,
                ready_count,
                failed_count,
                last_error,
                import_set_id
            ],
        )?;
        if affected != 1 {
            return Err(crate::connection::DbError::System(format!(
                "linux import set not found: {import_set_id}"
            )));
        }
        Ok(())
    }

    pub fn update_member_state_by_source(
        &self,
        data_source_id: &str,
        import_state: &str,
        last_error: Option<&str>,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let affected = self.conn.execute(
            "UPDATE linux_import_set_members
             SET import_state = ?1, last_error = ?2
             WHERE data_source_id = ?3",
            params![import_state, last_error, data_source_id],
        )?;
        if affected != 1 {
            return Err(crate::connection::DbError::System(format!(
                "linux import-set member is not bound to data source: {data_source_id}"
            )));
        }
        Ok(())
    }

    pub fn update_member_state(
        &self,
        import_set_id: &str,
        member_index: u32,
        import_state: &str,
        last_error: Option<&str>,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let changed = self.conn.execute(
            "UPDATE linux_import_set_members SET import_state=?3,last_error=?4
             WHERE import_set_id=?1 AND member_index=?2",
            params![import_set_id, member_index, import_state, last_error],
        )?;
        if changed != 1 {
            return Err(crate::DbError::System(
                "authorized import-set member is missing".into(),
            ));
        }
        Ok(())
    }

    pub fn has_member_source(&self, data_source_id: &str) -> DbResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM linux_import_set_members
                 WHERE data_source_id = ?1
             )",
            [data_source_id],
            |row| row.get(0),
        )?)
    }

    pub fn find_member_by_source(
        &self,
        data_source_id: &str,
    ) -> DbResult<Option<LinuxImportSetMemberRecord>> {
        self.conn
            .query_row(
                "SELECT import_set_id, member_index, source_path, source_kind,
                        data_source_id, import_state, last_error
                 FROM linux_import_set_members
                 WHERE data_source_id = ?1",
                [data_source_id],
                |row| {
                    Ok(LinuxImportSetMemberRecord {
                        import_set_id: row.get(0)?,
                        member_index: row.get::<_, i64>(1)?.max(0) as u32,
                        source_path: row.get(2)?,
                        source_kind: row.get(3)?,
                        data_source_id: row.get(4)?,
                        import_state: row.get(5)?,
                        last_error: row.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn find_members(&self, import_set_id: &str) -> DbResult<Vec<LinuxImportSetMemberRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT import_set_id, member_index, source_path, source_kind,
                    data_source_id, import_state, last_error
             FROM linux_import_set_members
             WHERE import_set_id = ?1
             ORDER BY member_index ASC",
        )?;
        let rows = statement.query_map([import_set_id], |row| {
            Ok(LinuxImportSetMemberRecord {
                import_set_id: row.get(0)?,
                member_index: row.get::<_, i64>(1)?.max(0) as u32,
                source_path: row.get(2)?,
                source_kind: row.get(3)?,
                data_source_id: row.get(4)?,
                import_state: row.get(5)?,
                last_error: row.get(6)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }
}
