use domain::structure_query::{RunRequest, RunSummary};
use source_kernel::active_case::ActiveCase;

use super::{snapshot, Result, StructureRunQueryError};

pub(super) fn get_run(active: &ActiveCase, request: &RunRequest) -> Result<RunSummary> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let connection = snapshot::connection(active, &request.case_id)?;
    let transaction = snapshot::transaction(&connection)?;
    let summary = snapshot::summary(&transaction, active, request)?;
    transaction.commit()?;
    Ok(summary)
}
