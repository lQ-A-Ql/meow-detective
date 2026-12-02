use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use super::{ExecutableCapability, PostImportError, PostImportRuntime};
use domain::{
    structure::{RunOwner, RunState, StructureInputRef, StructureSubmission},
    CaseId, JobId,
};
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_repo::{RunRecord, StructureRunRepo},
};
use structure_runtime::{
    structure_run_control_service::execute_and_publish,
    structure_run_service::StructureRunExecution,
};

#[derive(Clone)]
pub(super) struct Work {
    pub runtime: PostImportRuntime,
    pub source: String,
    pub kind: ExecutableCapability,
    pub root: PathBuf,
    pub job: JobId,
    pub owner: RunOwner,
}

impl Work {
    pub(super) fn new(
        runtime: &PostImportRuntime,
        root: &Path,
        run: &RunRecord,
    ) -> Result<Self, PostImportError> {
        let submission: StructureSubmission =
            serde_json::from_value(run.registration.request.payload.clone())?;
        let [StructureInputRef::Registered { capture }] = submission.inputs.as_slice() else {
            return Err(PostImportError::Interrupted);
        };
        let kind = match submission.analysis_profiles.first().map(String::as_str) {
            Some("native-artifacts") => ExecutableCapability::Artifacts,
            Some("native-timeline") => ExecutableCapability::Timeline,
            _ => return Err(PostImportError::Interrupted),
        };
        Ok(Self {
            runtime: runtime.clone(),
            source: capture.source.source_id.clone(),
            kind,
            root: root.to_path_buf(),
            job: JobId(
                run.registration
                    .job_id
                    .clone()
                    .ok_or(PostImportError::Interrupted)?,
            ),
            owner: run.registration.owner.clone(),
        })
    }
}

pub(super) fn run(work: Work, cancel: Arc<AtomicBool>) -> Result<(), PostImportError> {
    let conn = source_kernel::connection::open_existing_case_db(&work.root.join("app.db"))?;
    begin(&conn, &work)?;
    if StructureRunControlRepo::new(&conn)
        .snapshot(&work.owner)?
        .cancellation
        == Some(RunControlScope::Run)
    {
        cancel.store(true, Ordering::Release);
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
    let case = CaseId(work.owner.key.case_id.clone());
    let outcome = structure_runtime::structure_run_event_service::observe_structure_run(
        &work.root,
        &case,
        &work.owner,
        Some(progress.clone()),
        || {
            execute_and_publish(StructureRunExecution {
                connection: &conn,
                case_root: &work.root,
                active_case_id: &case,
                owner: &work.owner,
                cancel: &cancel,
                capabilities: &capabilities,
            })
        },
    );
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
    if matches!(state, RunState::Succeeded | RunState::Partial) {
        crate::case_projection_service::schedule_case_projection(
            &crate::case_projection_service::CaseProjectionRuntime {
                tasks: work.runtime.tasks.clone(),
                events: work.runtime.events.clone(),
            },
            &work.owner.key.case_id,
            &work.root,
        )?;
    }
    Ok(())
}

fn begin(connection: &rusqlite::Connection, work: &Work) -> Result<(), PostImportError> {
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let current = StructureRunRepo::new(&transaction)
        .get(&work.owner.key)?
        .ok_or(PostImportError::Interrupted)?;
    if current.registration.owner != work.owner || current.state != RunState::Queued {
        return Err(PostImportError::Interrupted);
    }
    if !JobRepo::new(&transaction).start(&work.job)? {
        return Err(PostImportError::Interrupted);
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}
