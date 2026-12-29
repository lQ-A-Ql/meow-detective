use crate::connection::DbResult;
#[cfg(feature = "test-fixtures")]
use crate::sql_builder::ClauseBuilder;
pub use domain::investigation_steps::InvestigationStep;
#[cfg(feature = "test-fixtures")]
pub use domain::investigation_steps::StepFilters;
#[cfg(feature = "test-fixtures")]
use domain::investigation_steps::StepPageKey;
use rusqlite::{params, Connection};

const STEP_COLUMNS: &str =
    "id, case_id, step_kind, params_json, timestamp, duration_ms, case_state_hash, success, error_code";

pub struct InvestigationStepRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> InvestigationStepRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    /// Record an investigation step.
    pub fn record_step(&self, step: &InvestigationStep) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let sql = format!(
            "INSERT INTO investigation_steps ({STEP_COLUMNS})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
        );
        self.conn.execute(
            &sql,
            params![
                step.id,
                step.case_id,
                step.step_kind,
                step.params_json,
                step.timestamp,
                step.duration_ms,
                step.case_state_hash,
                step.success.map(|b| b as i32),
                step.error_code,
            ],
        )?;
        Ok(())
    }

    /// List investigation steps for a case with optional filters, ordered by timestamp descending.
    #[cfg(feature = "test-fixtures")]
    pub(crate) fn list_steps(
        &self,
        case_id: &str,
        filters: &StepFilters,
    ) -> DbResult<Vec<InvestigationStep>> {
        let mut builder = ClauseBuilder::new();
        builder.push_eq("case_id", case_id.to_string());

        if let Some(ref kind) = filters.step_kind {
            builder.push_eq("step_kind", kind.to_string());
        }
        if let Some(success_val) = filters.success {
            builder.push_eq("success", success_val as i32);
        }

        let limit = filters.limit.unwrap_or(500);
        apply_after(&mut builder, filters.after.as_ref(), "timestamp");
        let limit_param = builder.push_param(limit);

        let sql = format!(
            "SELECT {STEP_COLUMNS} FROM investigation_steps
             {}
             ORDER BY timestamp DESC, id DESC
             LIMIT ?{limit_param}",
            builder.where_clause(),
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(builder.param_refs().as_slice(), row_to_step)?;
        let mut steps = Vec::new();
        for row in rows {
            steps.push(row?);
        }
        Ok(steps)
    }
}

impl<M: crate::CaseAccessMode> InvestigationStepRepo<'_, M> {
    /// Count only this case, step kind, import set and phase's recorded attempts.
    #[cfg(feature = "test-fixtures")]
    pub fn count_import_phase_steps(
        &self,
        case_id: &str,
        step_kind: &str,
        import_set_id: &str,
        phase: &str,
    ) -> DbResult<u64> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM investigation_steps
                 WHERE case_id = ?1 AND step_kind = ?2
                   AND json_extract(params_json, '$.importSetId') = ?3
                   AND json_extract(params_json, '$.phase') = ?4",
                params![case_id, step_kind, import_set_id, phase],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }
}

#[cfg(feature = "test-fixtures")]
fn row_to_step(row: &rusqlite::Row<'_>) -> rusqlite::Result<InvestigationStep> {
    Ok(InvestigationStep {
        id: row.get(0)?,
        case_id: row.get(1)?,
        step_kind: row.get(2)?,
        params_json: row.get(3)?,
        timestamp: row.get(4)?,
        duration_ms: row.get(5)?,
        case_state_hash: row.get(6)?,
        success: row.get::<_, Option<i32>>(7)?.map(|value| value != 0),
        error_code: row.get(8)?,
    })
}

#[cfg(feature = "test-fixtures")]
fn apply_after(builder: &mut ClauseBuilder, after: Option<&StepPageKey>, column: &str) {
    if let Some(after) = after {
        let position = builder.next_param();
        builder.push_raw(
            format!("({column}, id) < (?{position}, ?{})", position + 1),
            vec![after.timestamp.clone(), after.id.clone()],
        );
    }
}
