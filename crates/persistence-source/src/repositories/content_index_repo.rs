use persistence_fjall::{ArtifactRecordStore, ScanDirection};
use persistence_sqlite::DbResult;
use rusqlite::Connection;

pub struct ContentIndexRepo<'a, M: crate::session::SourceAccessMode = crate::session::ReadOnly> {
    conn: &'a Connection,
    access: crate::session::SourceReadView<'a>,
    _mode: std::marker::PhantomData<M>,
}
impl<'a> ContentIndexRepo<'a, crate::session::ReadOnly> {
    pub fn from_read_view(access: crate::session::SourceReadView<'a>) -> Self {
        Self::from_view(access)
    }
}

impl<'a, M: crate::session::SourceAccessMode> ContentIndexRepo<'a, M> {
    pub fn new(access: &'a (impl crate::session::SourceReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_view(access.read())
    }

    fn from_view(access: crate::session::SourceReadView<'a>) -> Self {
        Self {
            conn: access.into_connection(),
            access,
            _mode: std::marker::PhantomData,
        }
    }

    pub fn artifact_text(&self, source: &str, local: &str, global: &str) -> DbResult<String> {
        if crate::detail::source_id_raw(self.conn)?.is_some() {
            return self.native_artifact_text(source, local, global);
        }
        Err(persistence_sqlite::DbError::System(
            "source identity is missing".into(),
        ))
    }

    fn native_artifact_text(&self, source: &str, local: &str, global: &str) -> DbResult<String> {
        let owner = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
            persistence_sqlite::DbError::System("source identity is missing".into())
        })?;
        if owner != source {
            return Err(persistence_sqlite::DbError::System(
                "content index artifact source owner mismatch".into(),
            ));
        }
        let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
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
