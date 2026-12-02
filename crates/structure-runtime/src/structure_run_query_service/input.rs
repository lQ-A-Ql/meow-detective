use persistence_sqlite::repositories::{
    structure_run_input_repo::StructureRunInputRepo, structure_run_repo::StructureRunRepo,
};
use source_kernel::active_case::ActiveCase;
use transport::dto::{StructureRunInputDto, StructureRunInputRequestDto};

use super::{mapping, snapshot, Result, StructureRunQueryError};

pub(super) fn get(
    active: &ActiveCase,
    request: &StructureRunInputRequestDto,
) -> Result<StructureRunInputDto> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let connection = active
        .connection()
        .map_err(|_| StructureRunQueryError::SessionUnavailable)?;
    let transaction = snapshot::transaction(&connection)?;
    let run = snapshot::require_run(&transaction, active, &request.run_id)?;
    let attempt = StructureRunRepo::new(&transaction)
        .get_attempt(run.key(), &request.attempt_id)?
        .ok_or(StructureRunQueryError::Unavailable)?;
    let input = StructureRunInputRepo::new(&transaction)
        .find(&attempt.owner, &request.ticket_id)?
        .ok_or(StructureRunQueryError::Unavailable)?;
    let result = StructureRunInputDto {
        run_id: attempt.owner.key.run_id,
        attempt_id: attempt.owner.attempt_id,
        ticket_id: input.ticket_id,
        work_key: input.work_key,
        input_subject_id: input.definition.input_subject_id.clone(),
        definition_json: mapping::json(&input.definition)?,
        result_json: mapping::json(&input.result)?,
    };
    result
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    transaction.commit()?;
    Ok(result)
}
