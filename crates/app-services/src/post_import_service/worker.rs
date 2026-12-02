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
use structure_runtime::{
    structure_run_control_service::{execute_and_publish, publish_job_outcome},
    structure_run_service::StructureRunExecution,
};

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
        publish_job_outcome(
            &conn,
            &work.root,
            &work.owner,
            &work.job,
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
    let outcome = execute_and_publish(StructureRunExecution {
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
            let state = StructureRunRepo::new(&conn)
                .get(&work.owner.key)?
                .ok_or(PostImportError::Interrupted)?
                .state;
            super::result::publish(&conn, &work, state)?;
            progress.finish(state);
            if let Some(progress_error) = progress.take_error() {
                return Err(progress_error.into());
            }
            return Err(error.into());
        }
    };
    if matches!(state, RunState::Succeeded | RunState::Partial) {
        progress.publish();
    }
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
