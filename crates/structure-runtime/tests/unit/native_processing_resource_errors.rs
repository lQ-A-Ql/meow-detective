use super::*;
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePool;
use source_kernel::resources::Resources;

#[test]
fn exhausted_processing_resources_retain_admission_semantics_through_analysis_errors() {
    let pool = ResourcePool::new(Resources {
        bytes: 1,
        ..Default::default()
    });
    let _permit = pool
        .acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let busy = pool
        .acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None,
        )
        .err()
        .unwrap();
    assert!(matches!(busy, ResourceError::Busy));
    for error in [
        NativeProcessingError::Resource(busy),
        NativeProcessingError::Analysis(analysis_core::analysis_service::AnalysisServiceError::Io(
            busy.into_io(),
        )),
    ] {
        assert!(super::super::super::proof_state::is_admission_busy(
            &processing_error(error)
        ));
    }
}
