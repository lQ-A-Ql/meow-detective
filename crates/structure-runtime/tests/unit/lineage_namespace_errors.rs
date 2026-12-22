use source_kernel::resources::ResourceError;

use super::{namespace_page_error, LineagePublicationError, RunResourceError, RuntimeError};

#[test]
fn namespace_lineage_preserves_admission_busy() {
    let error = RuntimeError::from(RunResourceError::Admission(ResourceError::Busy));
    assert!(matches!(
        namespace_page_error(error),
        LineagePublicationError::Resource(ResourceError::Busy)
    ));
}

#[test]
fn namespace_lineage_keeps_non_resource_failures() {
    use std::io::{Error, ErrorKind};

    let error = RuntimeError::Io(Error::from(ErrorKind::PermissionDenied));
    assert!(matches!(
        namespace_page_error(error),
        LineagePublicationError::Io(error) if error.kind() == ErrorKind::PermissionDenied
    ));
    assert!(matches!(
        namespace_page_error(RuntimeError::InvalidOutput),
        LineagePublicationError::Io(error)
            if matches!(error.get_ref().and_then(|cause| cause.downcast_ref::<RuntimeError>()),
                Some(RuntimeError::InvalidOutput))
    ));
}
