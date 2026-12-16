use domain::structure_query::{ReceiptRequest, StructureReceipt, StructureReceiptBody};
use persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt;
use persistence_sqlite::repositories::{
    structure_receipt_repo::StructureReceiptRepo, structure_run_repo::StructureRunRepo,
};
use source_kernel::active_case::ActiveCase;

use super::{snapshot, Result, StructureRunQueryError};

pub(super) fn get(active: &ActiveCase, request: &ReceiptRequest) -> Result<StructureReceipt> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let (run_id, attempt_id, receipt_id) = (
        request.run_id.as_str(),
        request.attempt_id.as_str(),
        request.receipt_id.as_str(),
    );
    let mut connection = snapshot::connection(active, &request.case_id)?;
    connection.with_read_snapshot(|transaction| {
        let run = snapshot::require_run(&transaction, active, run_id)?;
        let attempt = StructureRunRepo::new(&transaction)
            .get_attempt(run.key(), attempt_id)?
            .ok_or(StructureRunQueryError::Unavailable)?;
        let receipt = StructureReceiptRepo::new(&transaction)
            .get_for_run(&attempt.owner, receipt_id)?
            .ok_or(StructureRunQueryError::Unavailable)?;
        let result = StructureReceipt {
            case_id: request.case_id.clone(),
            run_id: run_id.into(),
            attempt_id: attempt_id.into(),
            body: match receipt {
                StoredStructureReceipt::Range(value) => StructureReceiptBody::Range(value),
                StoredStructureReceipt::Snapshot(value) => StructureReceiptBody::Snapshot(value),
            },
        };
        Ok(result)
    })
}
