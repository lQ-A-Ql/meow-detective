use std::sync::Arc;

use domain::{structure::RunReference, structure_query::RunRequest};
use source_kernel::source_db::ActiveCase;
use source_kernel::task_runtime::TaskScope;

use crate::structure_runtime::RuntimeCapabilityPort;

use super::{
    metadata, OwnedRunSchedule, Result, RunTaskDispatch, StructureRunControlError,
    StructureRunControlService,
};

pub(super) fn start(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &RunRequest,
) -> Result<RunReference> {
    start_with_capabilities(service, active, request, Arc::clone(&service.capabilities))
}

pub(super) fn start_with_capabilities(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &RunRequest,
    capabilities: Arc<dyn RuntimeCapabilityPort>,
) -> Result<RunReference> {
    request
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    if request.case_id != active.meta.id.0 {
        return Err(StructureRunControlError::Unavailable);
    }
    let mut connection = active
        .write_session()
        .map_err(|_| StructureRunControlError::SessionUnavailable)?;
    let record = metadata::run(&*connection, &active.meta.id, &request.run_id)?;
    let job = metadata::job(&*connection, &record.record)?;
    Ok(service
        .schedule_owned(OwnedRunSchedule {
            connection: &mut connection,
            case_root: &active.case_root,
            owner: &record.record.registration.owner,
            job: &job,
            capabilities,
            dispatch: RunTaskDispatch::Immediate {
                scope: TaskScope::case(&active.meta.id.0, &job.0),
            },
        })?
        .reference)
}
