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

#[test]
fn unrelated_result_runtime_io_and_control_failures_keep_their_original_types() {
    use persistence_source::{analysis_results::AnalysisResultError, runtime::StorageRuntimeError};
    for error in [
        AnalysisResultError::Runtime(StorageRuntimeError::RegistryPoisoned),
        AnalysisResultError::Runtime(StorageRuntimeError::InvalidRoot(
            "not-a-result-store".into(),
        )),
        AnalysisResultError::Runtime(StorageRuntimeError::Control(DbError::System(
            "case control failure".into(),
        ))),
        AnalysisResultError::Runtime(StorageRuntimeError::Source(
            persistence_source::store::StorageError::Io(std::io::Error::from(
                std::io::ErrorKind::NotFound,
            )),
        )),
        AnalysisResultError::Io(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
        AnalysisResultError::Database(DbError::System("case database failure".into())),
    ] {
        assert!(
            matches!(super::saved_result_error(error), StructureImportError::Submission(error)
            if matches!(*error, StructureRunServiceError::Runtime(crate::structure_runtime::RuntimeError::AnalysisStorage(_))))
        );
    }
}
