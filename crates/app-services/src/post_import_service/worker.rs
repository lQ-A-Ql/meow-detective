use std::{
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use super::{ExecutableCapability, PostImportError, PostImportRuntime};
use domain::{
    structure::{RunOwner, RunState, StructureInputRef, StructureSubmission},
    CaseId, JobId,
};
use persistence_sqlite::repositories::structure_run_repo::{RunRecord, StructureRunRepo};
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
    let progress = Arc::new(super::progress::CapabilityProgress::new(
        &work,
        Arc::clone(&cancel),
    ));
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
            execute_and_publish(
                StructureRunExecution {
                    connection: &conn,
                    case_root: &work.root,
                    active_case_id: &case,
                    owner: &work.owner,
                    cancel: &cancel,
                    capabilities: &capabilities,
                },
                None,
                || {},
            )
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
            if let Some(progress_error) = progress.take_error() {
                return Err(progress_error.into());
            }
            return Err(error.into());
        }
    };
    super::result::publish(&conn, &work, state)?;
    if let Some(error) = progress.take_error() {
        return Err(error.into());
    }
    if matches!(state, RunState::Succeeded | RunState::Partial) {
        persistence_sqlite::repositories::structure_lifecycle_repo::StructureLifecycleRepo::new(
            &conn,
        )
        .enqueue_followup(&work.owner, "case-graph", 1)?;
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
