use super::{push_bounded, visiting, ArtifactRepo};
use domain::Artifact;
use persistence_sqlite::connection::DbResult;

impl<M: crate::session::SourceAccessMode> ArtifactRepo<'_, M> {
    pub fn delete_analysis_outputs_in_transaction(
        &self,
        source_object_id: &str,
        producer_prefix: &str,
    ) -> DbResult<usize>
    where
        M: crate::session::SourceWriteMode,
    {
        if let Some(store) = crate::detail::open_store_for_write_raw(self.conn)? {
            let source_id = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
                persistence_sqlite::DbError::System("source identity is missing".into())
            })?;
            return persistence_fjall::ArtifactRecordStore::from_source_store((*store).clone())
                .delete_by_source_object_where(
                    &source_id,
                    source_object_id,
                    persistence_fjall::PersistMode::SyncAll,
                    |record| {
                        record
                            .attrs
                            .get("extractorId")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|id| id.starts_with(producer_prefix))
                    },
                )
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()));
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }

    pub fn delete_analysis_outputs_by_extractor_in_transaction(
        &self,
        source_object_id: &str,
        extractor_id: &str,
    ) -> DbResult<usize>
    where
        M: crate::session::SourceWriteMode,
    {
        if let Some(store) = crate::detail::open_store_for_write_raw(self.conn)? {
            let source_id = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
                persistence_sqlite::DbError::System("source identity is missing".into())
            })?;
            return persistence_fjall::ArtifactRecordStore::from_source_store((*store).clone())
                .delete_by_source_object_where(
                    &source_id,
                    source_object_id,
                    persistence_fjall::PersistMode::SyncAll,
                    |record| {
                        record
                            .attrs
                            .get("extractorId")
                            .and_then(serde_json::Value::as_str)
                            == Some(extractor_id)
                    },
                )
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()));
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }

    pub fn list_analysis_outputs(
        &self,
        source_object_id: &str,
        producer_prefix: &str,
    ) -> DbResult<Vec<Artifact>> {
        if crate::detail::source_id_raw(self.conn)?.is_some() {
            let mut artifacts = Vec::new();
            self.visit_by_source_object(source_object_id, |artifact| {
                if artifact
                    .extractor_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with(producer_prefix))
                {
                    push_bounded(&mut artifacts, artifact)?;
                }
                Ok(())
            })?;
            return Ok(artifacts);
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }

    pub fn count_analysis_outputs(
        &self,
        source_object_id: &str,
        producer_prefix: &str,
    ) -> DbResult<u64> {
        if crate::detail::source_id_raw(self.conn)?.is_some() {
            let mut count = 0u64;
            self.visit_by_source_object(source_object_id, |artifact| {
                if artifact
                    .extractor_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with(producer_prefix))
                {
                    count = count.saturating_add(1);
                }
                Ok(())
            })?;
            return Ok(count);
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }

    pub fn count_for_source_object(&self, source_object_id: &str) -> DbResult<u64> {
        let mut count = 0u64;
        self.visit_by_source_object(source_object_id, |_| {
            count = count.saturating_add(1);
            Ok(())
        })?;
        Ok(count)
    }

    pub fn list_analysis_outputs_for_prefixes(
        &self,
        producer_prefixes: &[&str],
    ) -> DbResult<Vec<Artifact>> {
        if producer_prefixes.is_empty() {
            return Ok(Vec::new());
        }
        let records = visiting::records(self)?;
        records
            .into_iter()
            .filter(|record| {
                record
                    .attrs
                    .get("extractorId")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|id| {
                        producer_prefixes
                            .iter()
                            .any(|prefix| id.starts_with(prefix))
                    })
            })
            .map(visiting::decode)
            .collect()
    }

    pub fn list_analysis_outputs_for_sources(
        &self,
        source_object_ids: &[&str],
        producer_prefix: &str,
    ) -> DbResult<Vec<Artifact>> {
        if source_object_ids.is_empty() {
            return Ok(Vec::new());
        }
        if crate::detail::source_id_raw(self.conn)?.is_some() {
            let mut artifacts = Vec::new();
            self.visit_analysis_outputs_for_sources(
                source_object_ids,
                producer_prefix,
                |artifact| push_bounded(&mut artifacts, artifact),
            )?;
            return Ok(artifacts);
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }
}
