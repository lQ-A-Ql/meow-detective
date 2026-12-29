use super::ArtifactRepo;
use domain::Artifact;
use persistence_sqlite::DbResult;

impl<M: crate::session::SourceAccessMode> ArtifactRepo<'_, M> {
    pub fn insert_batch(
        &self,
        artifacts: &[Artifact],
        case_id: &str,
        source_id: &str,
    ) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.insert_batch_in_transaction(artifacts, case_id, source_id)
    }

    pub fn insert_batch_in_transaction(
        &self,
        artifacts: &[Artifact],
        _case_id: &str,
        source_id: &str,
    ) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        if !crate::detail::upsert_artifacts_raw(self.conn, artifacts, source_id)? {
            return Err(persistence_sqlite::DbError::System(
                "source detail storage is missing".into(),
            ));
        }
        Ok(())
    }
}
