use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use super::{PostImportError, PostImportRuntime};
use domain::{
    structure::{RunOwner, RunState},
    CaseId, JobId,
};
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    source_capability_repo::{SourceCapabilityRepo, SourceCapabilityRow},
    structure_run_repo::StructureRunRepo,
};
use structure_runtime::structure_run_service::{execute_structure_run, StructureRunExecution};

pub(super) struct Work {
    pub runtime: PostImportRuntime,
    pub row: SourceCapabilityRow,
    pub root: PathBuf,
    pub job: JobId,
    pub owner: RunOwner,
}

pub(super) fn run(work: Work, cancel: Arc<AtomicBool>) -> Result<(), PostImportError> {
    let conn = source_kernel::connection::open_existing_case_db(&work.root.join("app.db"))?;
    if !begin(&conn, &work)? {
        StructureRunRepo::new(&conn).transition(
            &work.owner,
            RunState::Queued,
            RunState::Cancelled,
        )?;
        structure_runtime::structure_import_service::publish_import_outcome(
            &conn,
            &work.root,
            &work.owner,
            RunState::Cancelled,
        )?;
        return Ok(());
    }
    let progress = Arc::new(super::progress::CapabilityProgress::new(
        &work,
        Arc::clone(&cancel),
    ));
    progress.start();
    let capabilities = work
        .runtime
        .capabilities
        .with_processing_progress(progress.clone());
    let outcome = execute_structure_run(StructureRunExecution {
        connection: &conn,
        case_root: &work.root,
        active_case_id: &CaseId(work.row.case_id.clone()),
        owner: &work.owner,
        cancel: &cancel,
        capabilities: &capabilities,
    });
    let state = match outcome {
        Ok(state) => state,
        Err(error) => {
            return failed(&conn, &work, &progress, error);
        }
    };
    if matches!(state, RunState::Succeeded | RunState::Partial) {
        progress.publish();
    }
    structure_runtime::structure_import_service::publish_import_outcome(
        &conn,
        &work.root,
        &work.owner,
        state,
    )?;
    super::result::publish(&conn, &work, state)?;
    progress.finish(state);
    if let Some(error) = progress.take_error() {
        return Err(error.into());
    }
    crate::case_projection_service::schedule_case_projection(
        &crate::case_projection_service::CaseProjectionRuntime {
            tasks: work.runtime.tasks.clone(),
            events: work.runtime.events.clone(),
        },
        &work.row.case_id,
        &work.root,
    )?;
    Ok(())
}

fn failed(
    connection: &rusqlite::Connection,
    work: &Work,
    progress: &super::progress::CapabilityProgress,
    error: structure_runtime::structure_run_service::StructureRunServiceError,
) -> Result<(), PostImportError> {
    let run = StructureRunRepo::new(connection)
        .get(&work.owner.key)?
        .ok_or(PostImportError::Interrupted)?;
    let state = if run.state == RunState::Queued {
        StructureRunRepo::new(connection).transition(
            &work.owner,
            RunState::Queued,
            RunState::Failed,
        )?;
        RunState::Failed
    } else {
        run.state
    };
    if state.is_terminal() || state == RunState::Interrupted {
        structure_runtime::structure_import_service::publish_import_outcome(
            connection,
            &work.root,
            &work.owner,
            state,
        )?;
        super::result::publish(connection, work, state)?;
    }
    progress.finish(state);
    if let Some(error) = progress.take_error() {
        return Err(error.into());
    }
    Err(error.into())
}

fn begin(connection: &rusqlite::Connection, work: &Work) -> Result<bool, PostImportError> {
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let rows = SourceCapabilityRepo::new(&transaction);
    let Some(mut current) = rows.get(
        &work.row.case_id,
        &work.row.data_source_id,
        &work.row.capability,
    )?
    else {
        return Ok(false);
    };
    if current.revision != work.row.revision
        || !matches!(current.state.as_str(), "pending" | "queued")
    {
        return Ok(false);
    }
    if !JobRepo::new(&transaction).start(&work.job)? {
        return Err(PostImportError::Interrupted);
    }
    current.state = "running".into();
    current.phase = Some("running".into());
    current.updated_at = chrono::Utc::now().to_rfc3339();
    rows.upsert(&current)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    super::result::status(&work.runtime, &current)?;
    Ok(true)
}
