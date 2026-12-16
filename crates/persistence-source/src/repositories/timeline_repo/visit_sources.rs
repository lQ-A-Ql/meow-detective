use super::{native, TimelineRepo};
use domain::TimelineEvent;
use persistence_sqlite::DbResult;

impl<M: crate::session::SourceAccessMode> TimelineRepo<'_, M> {
    pub fn visit_analysis_outputs_for_sources<F>(
        &self,
        source_object_ids: &[&str],
        producer_prefix: &str,
        mut visit: F,
    ) -> DbResult<()>
    where
        F: FnMut(TimelineEvent) -> DbResult<()>,
    {
        if source_object_ids.is_empty() {
            return Ok(());
        }
        if crate::detail::source_id_raw(self.conn)?.is_some() {
            let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
            let source_id = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
                persistence_sqlite::DbError::System("source identity is missing".into())
            })?;
            let repository =
                persistence_fjall::TimelineRecordStore::from_source_store((*store).clone());
            let snapshot = repository.read_snapshot();
            let mut source_object_ids = source_object_ids.to_vec();
            source_object_ids.sort_unstable();
            source_object_ids.dedup();
            for source_object_id in source_object_ids {
                let mut cursor = None;
                loop {
                    persistence_sqlite::read_operation::ensure_active()?;
                    let page = repository
                        .list_by_source_object(
                            &snapshot,
                            &source_id,
                            source_object_id,
                            cursor.as_deref(),
                            persistence_fjall::ScanDirection::Forward,
                            256,
                        )
                        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
                    for record in page.records {
                        let event = native::from_record(record);
                        if event
                            .parser_id
                            .as_deref()
                            .is_some_and(|id| id.starts_with(producer_prefix))
                        {
                            visit(event)?;
                        }
                    }
                    cursor = page.next_cursor;
                    if cursor.is_none() {
                        break;
                    }
                }
            }
            return Ok(());
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }
}
