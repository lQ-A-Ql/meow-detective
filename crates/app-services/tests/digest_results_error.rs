use evidence_access::{digest_service::DigestServiceError, file_service::FileServiceError};
use prost::Message;
use source_kernel::source_runtime::BindingError;
use transport::{proto::meow::digest::v1 as wire, CommandError};

#[test]
fn desktop_digest_results_encode_confirmed_invalidation_with_refresh_guidance() {
    let error = DigestServiceError::from(FileServiceError::Binding(BindingError::Changed));
    let bytes =
        transport::digest_results::response(Err(CommandError::from_typed_service_error(error)));
    let response = wire::ListDigestResultsResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::list_digest_results_response::Result::Error(error)) = response.result else {
        panic!("expected a typed digest error");
    };
    assert_eq!(error.code, "evidence_changed");
    assert_eq!(
        error.category,
        transport::proto::meow::common::v1::ErrorCategory::Security as i32
    );
    assert!(error.message.contains("refresh"));
    assert!(error.message.contains("select"));
    assert!(error.retryable);
    assert!(!error.message.contains("C:\\"));
}

#[test]
fn desktop_digest_io_remains_an_io_error_without_private_path_details() {
    let error = DigestServiceError::from(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "C:\\private\\case\\evidence.bin",
    ));
    let bytes =
        transport::digest_results::response(Err(CommandError::from_typed_service_error(error)));
    let response = wire::ListDigestResultsResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::list_digest_results_response::Result::Error(error)) = response.result else {
        panic!("expected a typed digest error");
    };
    assert_ne!(error.code, "evidence_changed");
    assert_eq!(
        error.category,
        transport::proto::meow::common::v1::ErrorCategory::Io as i32
    );
    assert!(!error.message.contains("private"));
}
