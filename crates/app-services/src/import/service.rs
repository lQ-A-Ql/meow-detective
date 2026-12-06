use domain::{
    structure::{RunOwner, RunState},
    CaseId, JobId,
};
use persistence_sqlite::repositories::structure_run_repo::{RunRecord, StructureRunRepo};
use source_kernel::active_case::ActiveCase;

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
        Self::default()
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

    pub fn cancel(
        &self,
        connection: &rusqlite::Connection,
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
        connection: &rusqlite::Connection,
        case_id: &CaseId,
        job_id: &JobId,
    ) -> Result<RunState, ImportError> {
        Ok(find_run(connection, case_id, job_id)?.state)
    }
}

fn find_run(
    connection: &rusqlite::Connection,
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
