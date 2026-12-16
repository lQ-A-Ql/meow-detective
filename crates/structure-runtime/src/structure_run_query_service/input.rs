use domain::structure_query::{RunInput, RunInputRequest};
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_db::ActiveCase;

use super::{snapshot, Result, StructureRunQueryError};

pub(super) fn get(active: &ActiveCase, request: &RunInputRequest) -> Result<RunInput> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let mut connection = snapshot::connection(active, &request.case_id)?;
    connection.with_read_snapshot(|transaction| {
        let run = snapshot::require_run(&transaction, active, &request.run_id)?;
        let attempt = StructureRunRepo::new(&transaction)
            .get_attempt(run.key(), &request.attempt_id)?
            .ok_or(StructureRunQueryError::Unavailable)?;
        let input = StructureRunInputRepo::new(&transaction)
            .find(&attempt.owner, &request.ticket_id)?
            .ok_or(StructureRunQueryError::Unavailable)?;
        let result = RunInput {
            case_id: request.case_id.clone(),
            run_id: attempt.owner.key.run_id,
            attempt_id: attempt.owner.attempt_id,
            ticket_id: input.ticket_id,
            work_key: input.work_key,
            input_subject_id: input.definition.input_subject_id.clone(),
            definition: input.definition,
            result: input.result,
        };
        Ok(result)
    })
}
