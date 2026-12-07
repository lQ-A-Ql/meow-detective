use persistence_sqlite::repositories::notebook_repo::{
    InvestigationStep, NotebookRepo, StepFilters,
};
use rusqlite::Connection;
use uuid::Uuid;

use super::{paging, NotebookError, NotebookPage};

/// Record an investigation step for audit/replay purposes.
///
#[allow(clippy::too_many_arguments)]
pub fn record_step(
    conn: &Connection,
    case_id: &str,
    step_kind: &str,
    params_json: &str,
    timestamp: &str,
    duration_ms: u32,
    success: bool,
    error_code: Option<&str>,
    case_state_hash: Option<&str>,
) -> Result<InvestigationStep, NotebookError> {
    let step = InvestigationStep {
        id: Uuid::new_v4().to_string(),
        case_id: case_id.to_string(),
        step_kind: step_kind.to_string(),
        params_json: params_json.to_string(),
        timestamp: timestamp.to_string(),
        duration_ms: Some(duration_ms as i64),
        case_state_hash: case_state_hash.map(str::to_string),
        success: Some(success),
        error_code: error_code.map(str::to_string),
    };

    NotebookRepo::new(conn).record_step(&step)?;

    Ok(step)
}

/// List investigation steps for a case, with optional filters.
pub fn list_steps(
    conn: &Connection,
    case_id: &str,
    filters: &StepFilters,
    cursor: Option<&str>,
) -> Result<NotebookPage<InvestigationStep>, NotebookError> {
    let limit = paging::limit(filters.limit)?;
    let transaction = conn.unchecked_transaction()?;
    let repo = NotebookRepo::new(&transaction);
    let state = paging::begin(
        &repo,
        case_id,
        paging::Collection::Steps,
        &(&filters.step_kind, filters.success, limit),
        cursor,
    )?;
    let mut bounded = filters.clone();
    bounded.limit = Some(limit + 1);
    bounded.after = state.after().cloned();
    let steps = repo.list_steps(case_id, &bounded)?;
    transaction.commit()?;
    state.finish(steps, limit, |step| {
        persistence_sqlite::repositories::notebook_repo::NotebookPageKey {
            timestamp: step.timestamp.clone(),
            id: step.id.clone(),
        }
    })
}
