use app_services::analysis::ArtifactServiceError;
use app_services::analysis::CaseOverviewError;
use app_services::evidence::FileServiceError;
use source_kernel::source_runtime::BindingError;
use transport::CommandError;

#[test]
fn binding_changes_retain_their_code_through_artifact_and_overview_errors() {
    let error = FileServiceError::Binding(BindingError::Changed);
    let artifact = ArtifactServiceError::from(error);
    let error = CommandError::from_typed_service_error(artifact);
    assert_eq!(error.code, "EVIDENCE_BINDING_CHANGED");
    assert_eq!(error.category, "validation");
    assert_eq!(error.recoverable, Some(true));
    let overview = CaseOverviewError::from(ArtifactServiceError::from(FileServiceError::Binding(
        BindingError::Changed,
    )));
    let error = CommandError::from_typed_service_error(overview);
    assert_eq!(error.code, "EVIDENCE_BINDING_CHANGED");
    assert_eq!(error.category, "validation");
    assert_eq!(error.recoverable, Some(true));
}
