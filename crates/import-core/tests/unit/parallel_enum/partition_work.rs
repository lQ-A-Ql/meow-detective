use super::*;
use persistence_source::staging::EnumerationCheckpoint;
use source_kernel::resources::ResourceError;

#[test]
fn partition_resource_wait_keeps_checkpoint_incomplete() {
    let mut completed = persistence_source::test_fixtures::in_memory().unwrap();
    let mut waiting = persistence_source::test_fixtures::in_memory().unwrap();
    let stats = EnumerationStats {
        file_count: 1,
        ..Default::default()
    };
    assert!(finish_partition(&mut completed, 1, Ok(stats))
        .error
        .is_none());

    let busy = ParallelEnumError::Io(ResourceError::Busy.into_io());
    let result = finish_partition(&mut waiting, 2, Err(busy));
    assert!(matches!(
        result
            .error
            .as_ref()
            .and_then(|error| ResourceError::find(error)),
        Some(ResourceError::Busy)
    ));
    assert_eq!(
        StagingRepo::enumeration_checkpoint(&waiting).unwrap(),
        EnumerationCheckpoint::Incomplete
    );
    assert_eq!(
        staging::get_staging_meta(&waiting, "status")
            .unwrap()
            .as_deref(),
        Some("waiting_resources")
    );
    assert!(matches!(
        StagingRepo::enumeration_checkpoint(&completed).unwrap(),
        EnumerationCheckpoint::Done(_)
    ));

    assert!(finish_partition(&mut waiting, 2, Ok(stats)).error.is_none());
    assert!(matches!(
        StagingRepo::enumeration_checkpoint(&waiting).unwrap(),
        EnumerationCheckpoint::Done(_)
    ));
}
