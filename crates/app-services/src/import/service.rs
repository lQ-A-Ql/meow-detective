use std::{path::Path, sync::Arc};

use domain::{
    import::ImportAcceptance,
    structure::{RunOwner, RunRecoveryFailure, RunRecoveryStage, RunReference, RunState},
    CaseId, JobId,
};
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};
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
    pub preparation_failure: Option<RunRecoveryFailure>,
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
        let mut connection = CaseWriteSession::open_existing(&active.db_path())?;
        self.submit_in_session(&mut connection, &active.meta.id, &active.case_root, request)
    }

    fn submit_in_session(
        &self,
        connection: &mut CaseWriteSession,
        case_id: &CaseId,
        case_root: &Path,
        request: ImportRequest,
    ) -> Result<ImportTask, ImportError> {
        let creation = submission::submit(connection, case_id, case_root, &request)?;
        let job_id = creation
            .run
            .registration
            .job_id
            .clone()
            .map(JobId)
            .ok_or(ImportError::MissingJob)?;
        let (state, preparation_failure) = connection.with_deferred_tx(|tx| {
            let snapshot = tx.read();
            let repository = StructureRunRepo::new(&snapshot);
            let owner = &creation.run.registration.owner;
            let attempt = repository
                .get_attempt(&owner.key, &owner.attempt_id)?
                .ok_or(ImportError::MissingTask)?;
            if attempt.owner != *owner {
                return Err(ImportError::MissingTask);
            }
            let failure = repository
                .recovery_failure(owner)?
                .filter(|failure| failure.stage == RunRecoveryStage::Preparation);
            Ok((attempt.state, failure))
        })?;
        Ok(ImportTask {
            job_id,
            owner: creation.run.registration.owner,
            replayed: !creation.created,
            state,
            preparation_failure,
        })
    }

    pub fn start(
        &self,
        connection: &mut CaseWriteSession,
        case_id: &CaseId,
        request: ImportRequest,
        tasks: &TaskManager,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<ImportAcceptance, ImportError> {
        let case_root = connection.case_root()?.ok_or(ImportError::Request(
            "Import requires an open case database",
        ))?;
        let task = self.submit_in_session(connection, case_id, &case_root, request)?;
        if task.preparation_failure.is_some() || task.state != RunState::Queued {
            return Ok(ImportAcceptance {
                reference: RunReference {
                    case_id: task.owner.key.case_id,
                    run_id: task.owner.key.run_id,
                    attempt_id: task.owner.attempt_id,
                    state: task.state,
                },
                job_id: task.job_id,
                preparation_failure: task.preparation_failure,
            });
        }
        let scheduled = schedule_owned_run(
            tasks,
            OwnedRunSchedule {
                connection,
                case_root: &case_root,
                owner: &task.owner,
                job: &task.job_id,
                capabilities,
                dispatch: RunTaskDispatch::Immediate {
                    scope: TaskScope::case(&case_id.0, &task.job_id.0),
                },
            },
        )?;
        Ok(ImportAcceptance {
            reference: scheduled.reference,
            job_id: task.job_id,
            preparation_failure: None,
        })
    }
}
