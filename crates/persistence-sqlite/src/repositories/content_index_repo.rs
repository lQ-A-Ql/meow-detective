use crate::{
    session::{CaseAccessMode, CaseReadAccess, CaseWriteMode, ReadOnly},
    DbError, DbResult,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::marker::PhantomData;

pub struct ContentIndexCheckpoint {
    pub after_id: String,
    pub summary_json: String,
    pub published: bool,
    pub build_id: Option<String>,
    pub index_generation: Option<String>,
    pub directory_published: bool,
    pub sealed: bool,
    pub index_opstamp: u64,
}

pub struct ContentIndexRepo<'a, M: CaseAccessMode = ReadOnly> {
    conn: &'a Connection,
    _mode: PhantomData<M>,
}

impl<'a, M: CaseAccessMode> ContentIndexRepo<'a, M> {
    pub fn new(access: &'a (impl CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(access))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            _mode: PhantomData,
        }
    }

    pub fn checkpoint(&self, key: &str) -> DbResult<Option<ContentIndexCheckpoint>> {
        self.conn.query_row("SELECT after_id,summary_json,published,build_id,index_generation,directory_published,sealed,index_opstamp FROM content_index_checkpoints WHERE fingerprint=?1",[key],|row|Ok(ContentIndexCheckpoint{after_id:row.get(0)?,summary_json:row.get(1)?,published:row.get(2)?,build_id:row.get(3)?,index_generation:row.get(4)?,directory_published:row.get(5)?,sealed:row.get(6)?,index_opstamp:row.get(7)?})).optional().map_err(Into::into)
    }
}

impl<M: CaseWriteMode> ContentIndexRepo<'_, M> {
    pub fn restart(
        &self,
        key: &str,
        source: &str,
        revision: &str,
        summary: &str,
        build_id: &str,
        generation: &str,
    ) -> DbResult<()> {
        let transaction = crate::atomic::AtomicWrite::new(self.conn)?;
        self.conn.execute(
            "DELETE FROM content_index_checkpoints WHERE fingerprint=?1",
            [key],
        )?;
        self.conn.execute("INSERT INTO content_index_checkpoints(fingerprint,data_source_id,source_revision,summary_json,build_id,index_generation) VALUES(?1,?2,?3,?4,?5,?6)",params![key,source,revision,summary,build_id,generation])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn save_page(
        &self,
        key: &str,
        after: &str,
        summary: &str,
        entries: &[(String, String)],
        opstamp: u64,
    ) -> DbResult<()> {
        let transaction = crate::atomic::AtomicWrite::new(self.conn)?;
        for (file, status) in entries {
            self.conn.execute("INSERT INTO content_index_entries(fingerprint,file_id,status) VALUES(?1,?2,?3) ON CONFLICT(fingerprint,file_id) DO UPDATE SET status=excluded.status",params![key,file,status])?;
        }
        self.conn.execute(
            "UPDATE content_index_checkpoints SET after_id=?2,summary_json=?3,index_opstamp=?4 WHERE fingerprint=?1 AND sealed=0",
            params![key, after, summary, opstamp],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn publish(&self, key: &str) -> DbResult<()> {
        let changed = self.conn.execute(
            "UPDATE content_index_checkpoints SET published=1,directory_published=1 WHERE fingerprint=?1 AND sealed=1",
            [key],
        )?;
        if changed != 1 {
            return Err(DbError::System(
                "content index publication has no seal".into(),
            ));
        }
        Ok(())
    }

    pub fn seal(&self, key: &str, summary: &str, opstamp: u64) -> DbResult<()> {
        let changed = self.conn.execute("UPDATE content_index_checkpoints SET sealed=1,summary_json=?2,index_opstamp=?3 WHERE fingerprint=?1 AND index_generation IS NOT NULL",params![key,summary,opstamp])?;
        if changed != 1 {
            return Err(DbError::System(
                "content index seal has no build identity".into(),
            ));
        }
        Ok(())
    }
}
