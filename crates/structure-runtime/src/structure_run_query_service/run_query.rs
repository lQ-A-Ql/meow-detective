use domain::structure_query::{RunRequest, RunSummary};
use source_kernel::source_db::ActiveCase;

use super::{snapshot, Result, StructureRunQueryError};

pub(super) fn get_run(active: &ActiveCase, request: &RunRequest) -> Result<RunSummary> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let mut connection = snapshot::connection(active, &request.case_id)?;
    connection.with_read_snapshot(|transaction| {
        let summary = snapshot::summary(&transaction, active, request)?;
        Ok(summary)
    })
}
