use persistence_fjall::{ArtifactRecordStore, ScanDirection};
use persistence_sqlite::DbResult;
use rusqlite::{params, Connection, OptionalExtension};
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
pub struct ContentIndexRepo<'a> {
    conn: &'a Connection,
}
impl<'a> ContentIndexRepo<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }
    pub fn checkpoint(&self, key: &str) -> DbResult<Option<ContentIndexCheckpoint>> {
        self.conn.query_row("SELECT after_id,summary_json,published,build_id,index_generation,directory_published,sealed,index_opstamp FROM content_index_checkpoints WHERE fingerprint=?1",[key],|row|Ok(ContentIndexCheckpoint{after_id:row.get(0)?,summary_json:row.get(1)?,published:row.get(2)?,build_id:row.get(3)?,index_generation:row.get(4)?,directory_published:row.get(5)?,sealed:row.get(6)?,index_opstamp:row.get(7)?})).optional().map_err(Into::into)
    }
    pub fn restart(
        &self,
        key: &str,
        source: &str,
        revision: &str,
        summary: &str,
        build_id: &str,
        generation: &str,
    ) -> DbResult<()> {
        let transaction = self.conn.unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM content_index_checkpoints WHERE fingerprint=?1",
            [key],
        )?;
        transaction.execute("INSERT INTO content_index_checkpoints(fingerprint,data_source_id,source_revision,summary_json,build_id,index_generation) VALUES(?1,?2,?3,?4,?5,?6)",params![key,source,revision,summary,build_id,generation])?;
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
        let tx = self.conn.unchecked_transaction()?;
        for (file, status) in entries {
            tx.execute("INSERT INTO content_index_entries(fingerprint,file_id,status) VALUES(?1,?2,?3) ON CONFLICT(fingerprint,file_id) DO UPDATE SET status=excluded.status",params![key,file,status])?;
        }
        tx.execute(
            "UPDATE content_index_checkpoints SET after_id=?2,summary_json=?3,index_opstamp=?4 WHERE fingerprint=?1 AND sealed=0",
            params![key, after, summary, opstamp],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn publish(&self, key: &str) -> DbResult<()> {
        let changed = self.conn.execute(
            "UPDATE content_index_checkpoints SET published=1,directory_published=1 WHERE fingerprint=?1 AND sealed=1",
            [key],
        )?;
        if changed != 1 {
            return Err(persistence_sqlite::DbError::System(
                "content index publication has no seal".into(),
            ));
        }
        Ok(())
    }
    pub fn seal(&self, key: &str, summary: &str, opstamp: u64) -> DbResult<()> {
        let changed = self.conn.execute("UPDATE content_index_checkpoints SET sealed=1,summary_json=?2,index_opstamp=?3 WHERE fingerprint=?1 AND index_generation IS NOT NULL",params![key,summary,opstamp])?;
        if changed != 1 {
            return Err(persistence_sqlite::DbError::System(
                "content index seal has no build identity".into(),
            ));
        }
        Ok(())
    }
    pub fn artifact_text(&self, source: &str, local: &str, global: &str) -> DbResult<String> {
        if crate::detail::source_id(self.conn)?.is_some() {
            return self.native_artifact_text(source, local, global);
        }
        Err(persistence_sqlite::DbError::System(
            "source identity is missing".into(),
        ))
    }

    fn native_artifact_text(&self, source: &str, local: &str, global: &str) -> DbResult<String> {
        let owner = crate::detail::source_id(self.conn)?.ok_or_else(|| {
            persistence_sqlite::DbError::System("source identity is missing".into())
        })?;
        if owner != source {
            return Err(persistence_sqlite::DbError::System(
                "content index artifact source owner mismatch".into(),
            ));
        }
        let store = crate::detail::require_source_store(self.conn)?;
        let repository = ArtifactRecordStore::from_source_store((*store).clone());
        let snapshot = repository.read_snapshot();
        let mut result = String::new();
        let mut rows = 0usize;
        for object_id in [local, global] {
            let mut cursor = None;
            loop {
                persistence_sqlite::read_operation::ensure_active()?;
                let page = repository
                    .list_by_source_object(
                        &snapshot,
                        source,
                        object_id,
                        cursor.as_deref(),
                        ScanDirection::Forward,
                        128,
                    )
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
                for record in page.records {
                    if rows == 128 {
                        return Ok(result);
                    }
                    let artifact = super::artifact_repo::decode_fjall_artifact(record)?;
                    let text = format!(
                        "{} {} {}",
                        artifact.title,
                        artifact.summary,
                        serde_json::to_string(&artifact.attrs).map_err(|error| {
                            persistence_sqlite::DbError::System(error.to_string())
                        })?
                    );
                    let text = text.chars().take(65_536).collect::<String>();
                    if result.len().saturating_add(text.len()) > 1024 * 1024 {
                        return Ok(result);
                    }
                    result.push_str(&text);
                    result.push('\n');
                    rows += 1;
                }
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
        }
        Ok(result)
    }
}
