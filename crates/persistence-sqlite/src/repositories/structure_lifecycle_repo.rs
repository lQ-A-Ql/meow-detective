use domain::structure::{RunOwner, RunState};
use rusqlite::{params, Connection, OptionalExtension};

use crate::{DbError, DbResult};

mod followups;
mod manifests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestBinding {
    pub run_id: String,
    pub job_id: String,
    pub request_sha256: String,
    pub input_sha256: Option<String>,
    pub desktop_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestHandoff {
    pub run_id: String,
    pub import_set_id: String,
    pub manifest_payload: String,
    pub manifest_sha256: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptOutcome {
    pub state: RunState,
    pub summary_schema: String,
    pub summary_json: String,
    pub summary_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptPublication {
    pub state: RunState,
    pub summary_sha256: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceTaskBinding {
    pub task_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCatalogHandoff {
    pub data_source_id: String,
    pub case_id: String,
    pub operation_id: String,
    pub attempt_id: String,
    pub handoff_json: String,
    pub handoff_sha256: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowupProjection {
    pub run_id: String,
    pub attempt_id: String,
    pub projection_kind: String,
    pub requested_version: u64,
    pub completed_version: u64,
    pub status: String,
    pub last_error: Option<String>,
}

pub struct StructureLifecycleRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> StructureLifecycleRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn find_request(
        &self,
        case_id: &str,
        client_request_key: &str,
    ) -> DbResult<Option<RequestBinding>> {
        self.conn
            .query_row(
                "SELECT run_id,job_id,request_sha256,input_sha256,desktop_sha256
                 FROM structure_request_bindings
                 WHERE case_id=?1 AND client_request_key=?2",
                params![case_id, client_request_key],
                |row| {
                    Ok(RequestBinding {
                        run_id: row.get(0)?,
                        job_id: row.get(1)?,
                        request_sha256: row.get(2)?,
                        input_sha256: row.get(3)?,
                        desktop_sha256: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn insert_request(
        &self,
        case_id: &str,
        client_request_key: &str,
        run_id: &str,
        job_id: &str,
        request_sha256: &str,
        input_sha256: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_request_bindings(
                case_id,client_request_key,run_id,job_id,request_sha256,input_sha256
             ) VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                case_id,
                client_request_key,
                run_id,
                job_id,
                request_sha256,
                input_sha256
            ],
        )?;
        Ok(())
    }

    pub fn bind_desktop_request(&self, case_id: &str, key: &str, digest: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let changed = self.conn.execute(
            "UPDATE structure_request_bindings SET desktop_sha256=?3
             WHERE case_id=?1 AND client_request_key=?2 AND desktop_sha256 IS NULL",
            params![case_id, key, digest],
        )?;
        if changed != 1 {
            return Err(DbError::System("desktop import binding is missing".into()));
        }
        Ok(())
    }

    pub fn upsert_source_catalog_handoff(
        &self,
        case_id: &str,
        data_source_id: &str,
        operation_id: &str,
        attempt_id: &str,
        handoff_json: &str,
        handoff_sha256: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_source_catalog_handoffs(
                data_source_id,case_id,operation_id,attempt_id,handoff_json,handoff_sha256,status
             ) VALUES(?1,?2,?3,?4,?5,?6,'prepared')
             ON CONFLICT(data_source_id) DO UPDATE SET
                case_id=excluded.case_id,operation_id=excluded.operation_id,
                attempt_id=excluded.attempt_id,handoff_json=excluded.handoff_json,
                handoff_sha256=excluded.handoff_sha256,status='prepared',
                error_message=NULL,updated_at=datetime('now')",
            params![
                data_source_id,
                case_id,
                operation_id,
                attempt_id,
                handoff_json,
                handoff_sha256
            ],
        )?;
        Ok(())
    }

    pub fn mark_source_catalog_handoff_published(
        &self,
        data_source_id: &str,
        operation_id: &str,
        attempt_id: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute(
            "UPDATE structure_source_catalog_handoffs
             SET status='published',error_message=NULL,updated_at=datetime('now')
             WHERE data_source_id=?1 AND operation_id=?2 AND attempt_id=?3
               AND status='prepared'",
            params![data_source_id, operation_id, attempt_id],
        )?;
        if updated != 1 {
            return Err(DbError::System(
                "source catalog handoff was not prepared".into(),
            ));
        }
        Ok(())
    }

    pub fn list_prepared_source_catalog_handoffs(
        &self,
        case_id: &str,
        limit: u16,
    ) -> DbResult<Vec<SourceCatalogHandoff>> {
        let mut statement = self.conn.prepare(
            "SELECT data_source_id,case_id,operation_id,attempt_id,
                    handoff_json,handoff_sha256,status
             FROM structure_source_catalog_handoffs
             WHERE case_id=?1 AND status='prepared'
             ORDER BY updated_at,data_source_id LIMIT ?2",
        )?;
        let rows = statement.query_map(params![case_id, limit], |row| {
            Ok(SourceCatalogHandoff {
                data_source_id: row.get(0)?,
                case_id: row.get(1)?,
                operation_id: row.get(2)?,
                attempt_id: row.get(3)?,
                handoff_json: row.get(4)?,
                handoff_sha256: row.get(5)?,
                status: row.get(6)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn mark_source_catalog_handoff_failed(
        &self,
        data_source_id: &str,
        message: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE structure_source_catalog_handoffs
             SET status='failed',error_message=?2,updated_at=datetime('now')
             WHERE data_source_id=?1",
            params![data_source_id, message],
        )?;
        Ok(())
    }

    pub fn get_outcome(&self, owner: &RunOwner) -> DbResult<Option<AttemptOutcome>> {
        self.conn
            .query_row(
                "SELECT state,summary_schema,summary_json,summary_sha256
                 FROM structure_run_attempt_outcomes
                 WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3",
                params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
                |row| {
                    Ok(AttemptOutcome {
                        state: decode_state(row.get::<_, String>(0)?)?,
                        summary_schema: row.get(1)?,
                        summary_json: row.get(2)?,
                        summary_sha256: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn insert_outcome(
        &self,
        owner: &RunOwner,
        state: RunState,
        summary_schema: &str,
        summary_json: &str,
        summary_sha256: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_run_attempt_outcomes(
                case_id,run_id,attempt_id,owner_id,state,summary_schema,summary_json,summary_sha256
             ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                state.as_str(),
                summary_schema,
                summary_json,
                summary_sha256
            ],
        )?;
        Ok(())
    }

    pub fn get_publication(&self, owner: &RunOwner) -> DbResult<Option<AttemptPublication>> {
        self.conn
            .query_row(
                "SELECT state,summary_sha256,status
                 FROM structure_run_attempt_publications
                 WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3",
                params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
                |row| {
                    Ok(AttemptPublication {
                        state: decode_state(row.get::<_, String>(0)?)?,
                        summary_sha256: row.get(1)?,
                        status: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn pending_run_ids(
        &self,
        case_id: &str,
        after_run_id: Option<&str>,
        limit: u16,
    ) -> DbResult<Vec<String>> {
        let mut statement = self.conn.prepare(
            "SELECT run.run_id
             FROM structure_runs AS run
             LEFT JOIN structure_run_attempt_publications AS publication
               ON publication.case_id=run.case_id AND publication.run_id=run.run_id
              AND publication.attempt_id=run.current_attempt_id
              AND publication.owner_id=run.owner_id
             WHERE run.case_id=?1 AND (?3 IS NULL OR run.run_id>?3)
               AND (run.state IN ('queued','running')
                    OR publication.status IS NULL
                    OR publication.status<>'published')
             ORDER BY run.run_id LIMIT ?2",
        )?;
        let rows = statement.query_map(params![case_id, limit, after_run_id], |row| row.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn prepare_publication(
        &self,
        owner: &RunOwner,
        state: RunState,
        summary_sha256: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_run_attempt_publications(
                case_id,run_id,attempt_id,owner_id,state,summary_sha256,status
             ) VALUES(?1,?2,?3,?4,?5,?6,'prepared')
             ON CONFLICT(case_id,run_id,attempt_id) DO NOTHING",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                state.as_str(),
                summary_sha256
            ],
        )?;
        Ok(())
    }

    pub fn mark_published(&self, owner: &RunOwner, summary_sha256: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute(
            "UPDATE structure_run_attempt_publications
             SET status='published',summary_sha256=?4,error_code=NULL,error_message=NULL,
                 published_at=COALESCE(published_at,datetime('now')),updated_at=datetime('now')
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
               AND status IN ('prepared','published')",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                summary_sha256
            ],
        )?;
        if updated != 1 {
            return Err(DbError::System(
                "attempt publication was not prepared".into(),
            ));
        }
        Ok(())
    }

    pub fn mark_publication_failed(
        &self,
        owner: &RunOwner,
        code: &str,
        message: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE structure_run_attempt_publications
             SET status='failed',error_code=?4,error_message=?5,updated_at=datetime('now')
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                code,
                message
            ],
        )?;
        Ok(())
    }

    pub fn bind_evidence_task(&self, owner: &RunOwner, task_id: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_run_evidence_tasks(
                task_id,case_id,run_id,attempt_id,owner_id
             ) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(task_id) DO UPDATE SET
                case_id=excluded.case_id,run_id=excluded.run_id,
                attempt_id=excluded.attempt_id,owner_id=excluded.owner_id",
            params![
                task_id,
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
        )?;
        Ok(())
    }

    pub fn find_evidence_task(&self, owner: &RunOwner) -> DbResult<Option<EvidenceTaskBinding>> {
        self.conn
            .query_row(
                "SELECT task_id FROM structure_run_evidence_tasks
                 WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id
                ],
                |row| {
                    Ok(EvidenceTaskBinding {
                        task_id: row.get(0)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn find_evidence_task_for_run(
        &self,
        case_id: &str,
        run_id: &str,
    ) -> DbResult<Option<EvidenceTaskBinding>> {
        self.conn
            .query_row(
                "SELECT task_id FROM structure_run_evidence_tasks
                 WHERE case_id=?1 AND run_id=?2
                 ORDER BY created_at DESC LIMIT 1",
                params![case_id, run_id],
                |row| {
                    Ok(EvidenceTaskBinding {
                        task_id: row.get(0)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }
}

fn decode_state(value: String) -> rusqlite::Result<RunState> {
    match value.as_str() {
        "queued" => Ok(RunState::Queued),
        "running" => Ok(RunState::Running),
        "succeeded" => Ok(RunState::Succeeded),
        "partial" => Ok(RunState::Partial),
        "failed" => Ok(RunState::Failed),
        "cancelled" => Ok(RunState::Cancelled),
        "interrupted" => Ok(RunState::Interrupted),
        _ => Err(rusqlite::Error::InvalidColumnType(
            0,
            "state".into(),
            rusqlite::types::Type::Text,
        )),
    }
}
