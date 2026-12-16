use super::{admission_io, LeafAdmissionError};
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourceKind;
use std::io::ErrorKind;

#[test]
fn leaf_admission_preserves_timeout_cancel_and_resource_causes() {
    for (error, expected) in [
        (LeafAdmissionError::DeadlineExceeded, ErrorKind::TimedOut),
        (LeafAdmissionError::Cancelled, ErrorKind::Interrupted),
        (
            LeafAdmissionError::Control(std::sync::Arc::new(std::io::Error::from(
                ErrorKind::Interrupted,
            ))),
            ErrorKind::Interrupted,
        ),
        (ResourceError::DeadlineExceeded.into(), ErrorKind::TimedOut),
        (ResourceError::Cancelled.into(), ErrorKind::Interrupted),
        (ResourceError::Busy.into(), ErrorKind::WouldBlock),
        (
            ResourceError::Limit {
                resource: ResourceKind::Bytes,
                required: u64::MAX,
                limit: 9_007_199_254_740_993,
            }
            .into(),
            ErrorKind::OutOfMemory,
        ),
        (LeafAdmissionError::AccountingOverflow, ErrorKind::Other),
    ] {
        let converted = admission_io(error);
        assert_eq!(converted.kind(), expected);
        assert!(converted
            .get_ref()
            .unwrap()
            .downcast_ref::<LeafAdmissionError>()
            .is_some());
        if let Some(resource) = ResourceError::find(&converted) {
            assert_eq!(resource.into_io().kind(), expected);
            if let ResourceError::Limit {
                required, limit, ..
            } = resource
            {
                assert_eq!(*required, u64::MAX);
                assert_eq!(*limit, 9_007_199_254_740_993);
            }
        }
    }
}
