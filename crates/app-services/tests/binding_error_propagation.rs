use app_services::{
    artifact_service::ArtifactServiceError, evidence::FileServiceError,
    v3_governance_service::V3GovernanceError,
};
use source_kernel::source_runtime::read_scope::BindingError;
use transport::CommandError;

#[test]
fn binding_changes_retain_their_code_through_artifact_and_governance_errors() {
    let error = FileServiceError::Binding(BindingError::Changed);
    let artifact = ArtifactServiceError::from(error);
    let error = CommandError::from_typed_service_error(artifact);
    assert_eq!(error.code, "EVIDENCE_BINDING_CHANGED");
    assert_eq!(error.category, "validation");
    assert_eq!(error.recoverable, Some(true));
    let governance = V3GovernanceError::from(ArtifactServiceError::from(
        FileServiceError::Binding(BindingError::Changed),
    ));
    let error = CommandError::from_typed_service_error(governance);
    assert_eq!(error.code, "EVIDENCE_BINDING_CHANGED");
    assert_eq!(error.category, "validation");
    assert_eq!(error.recoverable, Some(true));
}
