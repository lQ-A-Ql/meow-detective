use super::{catalog_reader_error, DbError, FileServiceError, ResourceError};
use std::io;

#[test]
fn nested_lvm_reader_busy_keeps_admission_kind_for_catalog_readers() {
    let error = io::Error::other(ResourceError::Busy.into_io());
    let result = catalog_reader_error(FileServiceError::Io(error));
    let DbError::Io(error) = result else {
        panic!("expected a typed catalog I/O error: {result:?}");
    };
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert!(matches!(
        ResourceError::find(&error),
        Some(ResourceError::Busy)
    ));
}
