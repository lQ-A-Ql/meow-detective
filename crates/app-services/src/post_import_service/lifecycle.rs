use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{ExecutableCapability, PostImportError, PostImportRuntime};
use crate::structure_run_capabilities::StructureRunCapabilityPort;
use domain::{
    structure::{RunOwner, RunState, StructureInputRef, StructureSubmission},
    JobId,
};
use import_core::pipeline::publish_application_event;
use import_core::pipeline::ApplicationEvent;
use import_core::pipeline::JobChange;
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::CaseWriteSession;
use structure_runtime::structure_runtime::{RunTaskCompletion, RunTaskEvent, RunTaskPhase};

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
            Some("native-search") => ExecutableCapability::Search,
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

pub(crate) struct ProcessingRunLifecycle {
    work: Work,
    progress: Arc<super::progress::CapabilityProgress>,
}

pub(super) fn capabilities(
    runtime: &PostImportRuntime,
    root: &Path,
    run: &RunRecord,
) -> Result<Arc<StructureRunCapabilityPort>, PostImportError> {
    let work = Work::new(runtime, root, run)?;
    let progress = Arc::new(super::progress::CapabilityProgress::new(&work));
    let lifecycle = Arc::new(ProcessingRunLifecycle {
        work,
        progress: Arc::clone(&progress),
    });
    Ok(Arc::new(
        runtime
            .capabilities
            .with_processing_progress(progress)
            .with_processing_run(lifecycle),
    ))
}

impl ProcessingRunLifecycle {
    pub(crate) fn persist_terminal(
        &self,
        connection: &mut CaseWriteSession,
        completion: &RunTaskCompletion<'_>,
    ) -> std::io::Result<()> {
        if completion.owner != &self.work.owner || completion.job != &self.work.job {
            return Err(std::io::Error::other(PostImportError::Interrupted));
        }
        super::result::persist_terminal(connection, &self.work, completion.state)
            .map_err(std::io::Error::other)
    }

    pub(crate) fn notify(&self, event: RunTaskEvent<'_>) -> std::io::Result<()> {
        self.progress.bind_cancellation(event.cancel);
        self.notify_run(event).map_err(std::io::Error::other)
    }

    fn notify_run(&self, event: RunTaskEvent<'_>) -> Result<(), PostImportError> {
        if event.owner != &self.work.owner || event.job != &self.work.job {
            return Err(PostImportError::Interrupted);
        }
        let change = match event.phase {
            RunTaskPhase::Queued => {
                super::result::active(&event.connection, &self.work)?;
                JobChange::Created("Source processing".into())
            }
            RunTaskPhase::Started => {
                super::result::active(&event.connection, &self.work)?;
                JobChange::Started("Source processing started".into())
            }
            RunTaskPhase::Finished(state) => {
                super::result::notify_terminal(&event.connection, &self.work, state)?;
                if let Some(error) = self.progress.take_error() {
                    return Err(error.into());
                }
                if matches!(state, RunState::Succeeded | RunState::Partial) {
                    crate::case_projection_service::schedule_case_projection(
                        &crate::case_projection_service::CaseProjectionRuntime {
                            tasks: Arc::clone(&self.work.runtime.tasks),
                            events: self.work.runtime.events.clone(),
                        },
                        &self.work.owner.key.case_id,
                        &self.work.root,
                    )?;
                    JobChange::Completed("Source processing completed".into())
                } else if state == RunState::Cancelled {
                    JobChange::Cancelled("Source processing cancelled".into())
                } else {
                    JobChange::Failed("Source processing failed".into())
                }
            }
        };
        publish_application_event(
            self.work.runtime.events.as_deref(),
            ApplicationEvent::Job {
                case_id: self.work.owner.key.case_id.clone(),
                job_id: self.work.job.0.clone(),
                change,
            },
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/post_import_completion.rs"]
mod tests;
