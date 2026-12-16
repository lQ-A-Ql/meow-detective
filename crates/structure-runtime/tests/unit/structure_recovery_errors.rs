use super::*;

#[test]
fn known_result_validation_and_generation_faults_have_precise_owned_codes() {
    use AnalysisResultError as E;
    for error in [
        E::SourceChanged,
        E::GenerationMismatch,
        E::GenerationRetired,
        E::DependencyMismatch,
    ] {
        assert_eq!(analysis(&error), Some(Code::ResultGenerationChanged));
    }
    for error in [
        E::OutputDigestMismatch,
        E::EnvelopeMismatch,
        E::ManifestMismatch,
        E::ContentConflict,
        E::SourceOwnerMismatch,
    ] {
        assert_eq!(analysis(&error), Some(Code::ResultInvalid));
    }
    assert_eq!(
        analysis(&E::Io(std::io::Error::from(std::io::ErrorKind::NotFound))),
        Some(Code::ResultMissing)
    );
}

#[test]
fn ordinary_io_case_database_and_unrelated_requests_remain_fatal() {
    assert!(analysis(&AnalysisResultError::Io(std::io::Error::from(
        std::io::ErrorKind::PermissionDenied
    )))
    .is_none());
    for error in [
        StructureRunControlError::InvalidRequest,
        StructureRunControlError::Database(persistence_sqlite::DbError::System(
            "result_missing".into(),
        )),
        StructureRunControlError::Lifecycle(std::io::Error::from(std::io::ErrorKind::NotFound)),
        StructureRunControlError::Run(RunRepoError::Database(persistence_sqlite::DbError::System(
            "result_invalid".into(),
        ))),
    ] {
        assert!(publication(&error).is_none());
    }
}

#[test]
fn import_and_runtime_wrappers_preserve_result_diagnosis_without_matching_text() {
    let error =
        StructureRunControlError::from(StructureImportError::ResultRecovery(Code::ResultMissing));
    assert_eq!(
        publication(&error),
        Some(RunRecoveryFailure {
            stage: RunRecoveryStage::Publication,
            code: Code::ResultMissing
        })
    );
    let error = StructureRunControlError::from(StructureRunServiceError::Runtime(
        RuntimeError::AnalysisStorage(AnalysisResultError::GenerationRetired),
    ));
    assert_eq!(
        publication(&error).unwrap().code,
        Code::ResultGenerationChanged
    );
    let error = StructureRunControlError::from(StructureRunServiceError::Runtime(
        RuntimeError::InvalidOutput,
    ));
    assert_eq!(publication(&error).unwrap().code, Code::ResultInvalid);
}
