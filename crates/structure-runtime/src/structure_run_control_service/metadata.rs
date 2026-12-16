use domain::{
    structure::RunReference,
    structure_query::{RunRequest, RunScope, RunSummary},
};
use domain::{
    structure::{RunKey, RunState},
    JobId,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_db::ActiveCase;

use super::{Result, StructureRunControlError};
use crate::structure_run_service::ValidatedRun;

pub(super) fn run(
    connection: &(impl CaseReadAccess + ?Sized),
    case_id: &domain::CaseId,
    run_id: &str,
) -> Result<ValidatedRun> {
    let key = RunKey {
        case_id: case_id.0.clone(),
        run_id: run_id.into(),
    };
    Ok(ValidatedRun::load(connection, &key)?)
}

pub(super) fn job(
    connection: &(impl CaseReadAccess + ?Sized),
    record: &RunRecord,
) -> Result<JobId> {
    let job = JobId(
        record
            .registration
            .job_id
            .clone()
            .ok_or(StructureRunControlError::JobBinding)?,
    );
    if JobRepo::new(connection).find_by_id(&job)?.is_none() {
        return Err(StructureRunControlError::JobBinding);
    }
    Ok(job)
}

pub(super) fn scope(scope: &RunScope) -> Result<RunControlScope> {
    scope
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    Ok(match scope {
        RunScope::Run => RunControlScope::Run,
        RunScope::Targets { target_ids } => RunControlScope::Targets {
            target_ids: target_ids.iter().cloned().collect(),
        },
    })
}

pub(super) fn response(
    case_id: &str,
    run_id: &str,
    attempt_id: &str,
    state: RunState,
) -> RunReference {
    RunReference {
        case_id: case_id.into(),
        run_id: run_id.into(),
        attempt_id: attempt_id.into(),
        state,
    }
}

pub(super) fn summary(active: &ActiveCase, run_id: String) -> Result<RunSummary> {
    Ok(
        crate::structure_run_query_service::StructureRunQueryService::new().get_run(
            active,
            &RunRequest {
                case_id: active.meta.id.0.clone(),
                run_id,
            },
        )?,
    )
}
