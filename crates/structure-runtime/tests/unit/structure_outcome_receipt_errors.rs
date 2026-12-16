use super::saved_receipt_error;
use crate::structure_import_service::StructureImportError;
use crate::structure_run_service::StructureRunServiceError;
use domain::structure::RunRecoveryCode;
use persistence_sqlite::{repositories::StructureReceiptError, DbError};

#[test]
fn only_invalid_or_mismatched_saved_receipts_are_run_local_results() {
    for error in [
        StructureReceiptError::Invalid("stored receipt JSON"),
        StructureReceiptError::Binding,
    ] {
        assert!(matches!(
            saved_receipt_error(error),
            StructureImportError::ResultRecovery(RunRecoveryCode::ResultInvalid)
        ));
    }
    let database = saved_receipt_error(StructureReceiptError::Database(DbError::System(
        "fixture case database failure".into(),
    )));
    assert!(matches!(database, StructureImportError::Submission(error)
        if matches!(*error, StructureRunServiceError::Receipt(StructureReceiptError::Database(_)))));
    let unrelated = saved_receipt_error(StructureReceiptError::LostOwner);
    assert!(matches!(unrelated, StructureImportError::Submission(error)
        if matches!(*error, StructureRunServiceError::Receipt(StructureReceiptError::LostOwner))));
}
