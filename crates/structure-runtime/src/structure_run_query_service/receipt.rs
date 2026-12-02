use persistence_sqlite::repositories::{
    structure_receipt_repo::StructureReceiptRepo, structure_run_repo::StructureRunRepo,
};
use source_kernel::active_case::ActiveCase;
use transport::dto::{StructureReceiptDto, StructureReceiptRequestDto};

use super::{snapshot, Result, StructureRunQueryError};

pub(super) fn get(
    active: &ActiveCase,
    request: &StructureReceiptRequestDto,
) -> Result<StructureReceiptDto> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let (run_id, attempt_id, receipt_id) = (
        request.run_id.as_str(),
        request.attempt_id.as_str(),
        request.receipt_id.as_str(),
    );
    let connection = active
        .connection()
        .map_err(|_| StructureRunQueryError::SessionUnavailable)?;
    let transaction = snapshot::transaction(&connection)?;
    let run = snapshot::require_run(&transaction, active, run_id)?;
    let attempt = StructureRunRepo::new(&transaction)
        .get_attempt(run.key(), attempt_id)?
        .ok_or(StructureRunQueryError::Unavailable)?;
    let receipt = StructureReceiptRepo::new(&transaction)
        .get_for_run(&attempt.owner, receipt_id)?
        .ok_or(StructureRunQueryError::Unavailable)?;
    let receipt_json =
        serde_json::to_string(&receipt).map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    let result = StructureReceiptDto {
        run_id: run_id.into(),
        attempt_id: attempt_id.into(),
        receipt_id: receipt.id().into(),
        receipt_json,
    };
    result
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    transaction.commit()?;
    Ok(result)
}
