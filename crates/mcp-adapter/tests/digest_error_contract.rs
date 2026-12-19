use app_services::tasks::EvidenceTaskError;
use evidence_access::digest_service::DigestServiceError;
use mcp_adapter::McpHostServiceError;
use source_kernel::source_runtime::BindingError;
use transport::CommandError;

fn changed() -> DigestServiceError {
    evidence_access::file_service::FileServiceError::Binding(BindingError::Changed).into()
}

#[test]
fn mcp_existing_task_wrapper_preserves_the_confirmed_digest_invalidation_contract() {
    let operation = case_operations::OperationError::new(EvidenceTaskError::Digest(changed()));
    assert!(std::error::Error::source(&operation)
        .unwrap()
        .is::<EvidenceTaskError>());
    let error = McpHostServiceError::EvidenceTask(operation);
    let response = serde_json::to_value(CommandError::from_typed_service_error(error)).unwrap();
    assert_eq!(response["code"], "evidence_changed");
    assert_eq!(response["category"], "security");
    assert_eq!(response["recoverable"], true);
    let message = response["message"].as_str().unwrap();
    assert!(message.contains("refresh"));
    assert!(message.contains("select"));
    assert!(!message.contains("C:\\"));
}

#[test]
fn mcp_real_digest_io_is_neither_evidence_changed_nor_a_private_path() {
    let digest = DigestServiceError::from(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "C:\\private\\case\\evidence.bin",
    ));
    let error = McpHostServiceError::EvidenceTask(case_operations::OperationError::new(
        EvidenceTaskError::Digest(digest),
    ));
    let response = serde_json::to_value(CommandError::from_typed_service_error(error)).unwrap();
    assert_ne!(response["code"], "evidence_changed");
    assert_eq!(response["category"], "io");
    assert!(!response["message"].as_str().unwrap().contains("private"));
}
