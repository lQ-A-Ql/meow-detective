use std::collections::HashMap;

use domain::evidence_lineage::ReceiptRef;
use persistence_sqlite::repositories::{
    source_capability_repo::SourceCapabilityRow, structure_receipt_repo::StructureReceiptRepo,
};

use super::CapabilityServiceError;

pub(super) fn confirmed(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    rows: &HashMap<String, SourceCapabilityRow>,
) -> Result<HashMap<String, (ReceiptRef, String)>, CapabilityServiceError> {
    let receipts = StructureReceiptRepo::new(connection);
    let mut results = HashMap::new();
    for (kind, row) in rows {
        let Some(receipt_id) = &row.result_receipt_id else {
            continue;
        };
        let receipt = receipts
            .confirmed_snapshot(&row.case_id, receipt_id)?
            .ok_or(persistence_sqlite::DbError::System(
                "capability analysis result is not confirmed".into(),
            ))?;
        if !row.matches_receipt(&receipt) || row.result_generation_name.is_none() {
            return Err(persistence_sqlite::DbError::System(
                "capability analysis result does not match its receipt".into(),
            )
            .into());
        }
        results.insert(
            kind.clone(),
            (ReceiptRef::from_snapshot(&receipt)?, receipt.output_sha256),
        );
    }
    Ok(results)
}
