mod error;
mod submission;

use std::sync::Arc;

use domain::{analysis_query::requests::PluginRunRequest, structure::RunReference, JobId};
use source_kernel::source_db::ActiveCase;
use source_kernel::task_runtime::TaskManager;
use source_kernel::task_runtime::TaskPriority;
use source_kernel::task_runtime::TaskScope;
use structure_runtime::{
    structure_run_control_service::{schedule_owned_run, OwnedRunSchedule, RunTaskDispatch},
    structure_runtime::RuntimeCapabilityPort,
};

pub use error::AnalysisError;

#[derive(Default)]
pub struct AnalysisService;

impl AnalysisService {
    pub fn new() -> Self {
        Self
    }

    pub fn start(
        &self,
        active: &ActiveCase,
        request: PluginRunRequest,
        tasks: &TaskManager,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<RunReference, AnalysisError> {
        if request.capture.source.case_id != active.meta.id.0 {
            return Err(AnalysisError::ForeignCase);
        }
        let mut connection = source_kernel::source_db::open_existing_case_db(&active.db_path())?;
        let run = submission::submit(&mut connection, &active.case_root, &request)?;
        let owner = &run.run.registration.owner;
        let job = run
            .run
            .registration
            .job_id
            .as_ref()
            .map(|job| JobId(job.clone()))
            .ok_or(AnalysisError::MissingJob)?;
        Ok(schedule_owned_run(
            tasks,
            OwnedRunSchedule {
                connection: &mut connection,
                case_root: &active.case_root,
                owner,
                job: &job,
                capabilities,
                dispatch: RunTaskDispatch::Queued {
                    scope: TaskScope::data_source(
                        &active.meta.id.0,
                        &request.capture.source.source_id,
                        format!(
                            "structure-processing|{}|{}|plugins",
                            active.meta.id.0, request.capture.source.source_id
                        ),
                    ),
                    priority: TaskPriority::Interactive,
                },
            },
        )?
        .reference)
    }
}
