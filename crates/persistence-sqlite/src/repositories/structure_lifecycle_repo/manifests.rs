use super::{ManifestHandoff, StructureLifecycleRepo};
use crate::DbResult;
use rusqlite::{params, OptionalExtension};

impl<M: crate::CaseAccessMode> StructureLifecycleRepo<'_, M> {
    pub fn find_manifest(&self, case_id: &str, run_id: &str) -> DbResult<Option<ManifestHandoff>> {
        Ok(self
            .conn
            .query_row(
                "SELECT run_id,import_set_id,manifest_payload,manifest_sha256,status
             FROM structure_import_manifest_handoffs WHERE case_id=?1 AND run_id=?2",
                params![case_id, run_id],
                read,
            )
            .optional()?)
    }

    pub fn insert_manifest(
        &self,
        case_id: &str,
        run_id: &str,
        import_set_id: &str,
        manifest_schema: &str,
        manifest_payload: &str,
        manifest_sha256: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_import_manifest_handoffs(
                run_id,case_id,import_set_id,manifest_schema,manifest_payload,manifest_sha256,status)
             VALUES(?1,?2,?3,?4,?5,?6,'prepared')",
            params![run_id,case_id,import_set_id,manifest_schema,manifest_payload,manifest_sha256],
        )?;
        Ok(())
    }

    pub fn mark_manifest_written(&self, case_id: &str, run_id: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE structure_import_manifest_handoffs SET status='written',error_message=NULL,updated_at=datetime('now')
             WHERE case_id=?1 AND run_id=?2 AND status IN ('prepared','failed')",
            params![case_id, run_id],
        )?;
        Ok(())
    }

    pub fn mark_manifest_failed(&self, case_id: &str, run_id: &str, message: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE structure_import_manifest_handoffs SET status='failed',error_message=?3,updated_at=datetime('now')
             WHERE case_id=?1 AND run_id=?2 AND status<>'written'",
            params![case_id, run_id, message],
        )?;
        Ok(())
    }

    pub fn list_pending_manifests(
        &self,
        case_id: &str,
        after: &str,
    ) -> DbResult<Vec<ManifestHandoff>> {
        let mut statement = self.conn.prepare(
            "SELECT run_id,import_set_id,manifest_payload,manifest_sha256,status FROM structure_import_manifest_handoffs
             WHERE case_id=?1 AND run_id>?2 AND status IN ('prepared','failed') ORDER BY run_id LIMIT 128",
        )?;
        let rows = statement.query_map(params![case_id, after], read)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<ManifestHandoff> {
    Ok(ManifestHandoff {
        run_id: row.get(0)?,
        import_set_id: row.get(1)?,
        manifest_payload: row.get(2)?,
        manifest_sha256: row.get(3)?,
        status: row.get(4)?,
    })
}
