use std::sync::Arc;

use domain::{
    structure::{RunOwner, RunReference, RunState},
    CaseId, JobId,
};
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_db::ActiveCase;
use source_kernel::task_runtime::TaskManager;
use source_kernel::task_runtime::TaskScope;
use structure_runtime::runs::schedule_owned_run;
use structure_runtime::runs::OwnedRunSchedule;
use structure_runtime::runs::RunTaskDispatch;
use structure_runtime::structure_runtime::RuntimeCapabilityPort;

use super::{submission, ImportError, ImportRequest};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportTask {
    pub job_id: JobId,
    pub owner: RunOwner,
    pub replayed: bool,
    pub state: RunState,
}

#[derive(Default)]
pub struct ImportService;

impl ImportService {
    pub fn new() -> Self {
        Self
    }

    pub fn submit(
        &self,
        active: &ActiveCase,
        request: ImportRequest,
    ) -> Result<ImportTask, ImportError> {
        let creation = submission::submit(active, &request)?;
        let job_id = creation
            .run
            .registration
            .job_id
            .clone()
            .map(JobId)
            .ok_or(ImportError::MissingJob)?;
        Ok(ImportTask {
            job_id,
            owner: creation.run.registration.owner,
            replayed: !creation.created,
            state: creation.run.state,
        })
    }

    pub fn start(
        &self,
        active: &ActiveCase,
        request: ImportRequest,
        tasks: &TaskManager,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<RunReference, ImportError> {
        let task = self.submit(active, request)?;
        let mut connection = source_kernel::source_db::open_existing_case_db(&active.db_path())?;
        let scheduled = schedule_owned_run(
            tasks,
            OwnedRunSchedule {
                connection: &mut connection,
                case_root: &active.case_root,
                owner: &task.owner,
                job: &task.job_id,
                capabilities,
                dispatch: RunTaskDispatch::Immediate {
                    scope: TaskScope::case(&active.meta.id.0, &task.job_id.0),
                },
            },
        )?;
        Ok(scheduled.reference)
    }

    pub fn cancel(
        &self,
        connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
        case_id: &CaseId,
        job_id: &JobId,
    ) -> Result<bool, ImportError> {
        find_run(connection, case_id, job_id)?;
        Ok(crate::job_service::request_cancellation(
            connection,
            job_id,
            "Cancel requested by user",
        )?)
    }

    pub fn status(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_id: &CaseId,
        job_id: &JobId,
    ) -> Result<RunState, ImportError> {
        Ok(find_run(connection, case_id, job_id)?.state)
    }
}

fn find_run(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &CaseId,
    job_id: &JobId,
) -> Result<RunRecord, ImportError> {
    let run = StructureRunRepo::new(connection)
        .find_by_job(&job_id.0)?
        .ok_or(ImportError::MissingTask)?;
    if run.registration.owner.key.case_id != case_id.0 {
        return Err(ImportError::ForeignCase);
    }
    Ok(run)
}
