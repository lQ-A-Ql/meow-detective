use super::TimelineRepo;
use domain::TimelineEvent;
use persistence_sqlite::DbResult;

impl<M: crate::session::SourceAccessMode> TimelineRepo<'_, M> {
    pub fn insert_batch(&self, events: &[TimelineEvent]) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.insert_batch_with_case(events, "")
    }

    pub fn insert_batch_with_case(&self, events: &[TimelineEvent], _case: &str) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        if let Some(source) = crate::detail::source_id_raw(self.conn)? {
            if crate::detail::upsert_timeline_raw(self.conn, events, &source)? {
                return Ok(());
            }
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }

    pub fn insert_batch_with_case_in_transaction(
        &self,
        events: &[TimelineEvent],
        _case: &str,
    ) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        if let Some(source) = crate::detail::source_id_raw(self.conn)? {
            if crate::detail::upsert_timeline_raw(self.conn, events, &source)? {
                return Ok(());
            }
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }
}
