use domain::structure_query::{PlanRunRequest, RunPlan, RunSummary};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_db::ActiveCase;

use crate::structure_run_service::submit_structure_run;

use super::{metadata, Result, StructureRunControlError};

pub(super) fn plan(active: &ActiveCase, request: &PlanRunRequest) -> Result<RunSummary> {
    request
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    let submission = request
        .submission
        .canonicalized()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    if submission.case_id != active.meta.id.0 {
        return Err(StructureRunControlError::Unavailable);
    }
    let creation = {
        let connection = active
            .write_session()
            .map_err(|_| StructureRunControlError::SessionUnavailable)?;
        let existing = StructureRunRepo::new(&*connection)
            .find_by_client_key(&active.meta.id.0, &request.client_request_key)?;
        let job = match &existing {
            Some(record) => metadata::job(&*connection, record)?,
            None => JobRepo::new(&*connection).create(&active.meta.id.0, "Structure run")?,
        };
        let creation = submit_structure_run(
            &*connection,
            &active.meta.id,
            &submission,
            &request.client_request_key,
            Some(job.0.clone()),
        );
        match creation {
            Ok(creation) => creation,
            Err(error) => {
                if existing.is_none() {
                    JobRepo::new(&*connection).fail(&job, "Structure request rejected")?;
                }
                return Err(error.into());
            }
        }
    };
    let mut summary = metadata::summary(active, creation.run.key().run_id.clone())?;
    summary.plan = Some(RunPlan {
        request_sha256: creation.run.registration.request.request_sha256,
        submission,
    });
    Ok(summary)
}
