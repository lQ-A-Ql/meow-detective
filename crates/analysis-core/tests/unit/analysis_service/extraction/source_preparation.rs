use super::*;
use source_kernel::resources::ResourceError;

#[test]
fn evtx_stream_completion_preserves_resource_busy_instead_of_deferring() {
    let error = AnalysisServiceError::Io(ResourceError::Busy.into_io());
    let returned = evtx_stream_completion(Err(error)).err().unwrap();
    assert!(matches!(returned, AnalysisServiceError::Io(_)));
    assert!(matches!(
        ResourceError::find(&returned),
        Some(ResourceError::Busy)
    ));

    let ordinary = evtx_stream_completion(Err(AnalysisServiceError::Io(std::io::Error::other(
        "transient read failure",
    ))))
    .unwrap();
    assert!(matches!(ordinary, CandidateCompletionKind::Deferred(_)));
}

#[test]
fn resource_error_helper_extracts_wrapped_busy_from_reader_open_failures() {
    let wrapped = std::io::Error::other(ResourceError::Busy.into_io());
    let preserved = resource_error(&wrapped).unwrap();
    assert!(matches!(preserved, AnalysisServiceError::Io(_)));
    assert!(matches!(
        ResourceError::find(&preserved),
        Some(ResourceError::Busy)
    ));
    assert!(resource_error(&std::io::Error::other("ordinary io error")).is_none());
}
