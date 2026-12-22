use ceph_reconstruction::import_pipeline::CephMetadataError;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePool;
use source_kernel::resources::Resources;

fn sst_source(error: impl std::error::Error + Send + Sync + 'static) -> CephMetadataError {
    CephMetadataError::from(rocksdb_wire::RocksDbWireError::SstSourceRead {
        offset: 53,
        length: 17,
        source: Box::new(error),
    })
}

#[test]
fn real_resource_admission_errors_keep_limits_and_codes_through_source_reads() {
    let pool = ResourcePool::new(Resources::default());
    let failure = pool
        .try_acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None,
        )
        .err()
        .unwrap();
    let error = sst_source(CephMetadataError::Io(failure.into_io()));
    assert!(matches!(
        ResourceError::find(&error),
        Some(ResourceError::Limit {
            required: 1,
            limit: 0,
            ..
        })
    ));
    assert_eq!(error.category(), ErrorCategory::Validation);
    assert_eq!(error.code(), Some("RESOURCE_LIMIT"));
    let details = error.safe_details().unwrap();
    assert_eq!(details["required"], "1");
    assert_eq!(details["limit"], "0");
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn source_io_control_categories_do_not_depend_on_diagnostic_words() {
    for (kind, category) in [
        (std::io::ErrorKind::Interrupted, ErrorCategory::Cancelled),
        (std::io::ErrorKind::TimedOut, ErrorCategory::Timeout),
        (std::io::ErrorKind::UnexpectedEof, ErrorCategory::Io),
        (std::io::ErrorKind::PermissionDenied, ErrorCategory::Io),
    ] {
        let error = sst_source(CephMetadataError::Io(std::io::Error::new(
            kind,
            "parser unsupported timeout cancelled",
        )));
        assert_eq!(error.category(), category);
        let CephMetadataError::SourceRead { source, .. } = error else {
            panic!("source error must remain typed");
        };
        let source = source.downcast::<CephMetadataError>().unwrap();
        let CephMetadataError::Io(source) = source.as_ref() else {
            panic!("original I/O cause must remain available");
        };
        assert_eq!(source.kind(), kind);
    }
}

#[test]
fn source_invalidation_keeps_its_identity_and_validation_code() {
    let error = sst_source(CephMetadataError::Io(std::io::Error::other(
        source_kernel::source_runtime::SourceInvalidated,
    )));
    assert_eq!(error.category(), ErrorCategory::Validation);
    assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
    let CephMetadataError::SourceRead { source, .. } = error else {
        panic!("source failure must retain its typed cause");
    };
    let source = source.downcast::<CephMetadataError>().unwrap();
    let CephMetadataError::Io(source) = source.as_ref() else {
        panic!("source invalidation must retain its I/O wrapper");
    };
    assert!(source
        .get_ref()
        .unwrap()
        .is::<source_kernel::source_runtime::SourceInvalidated>());
}

#[test]
fn recovery_spool_errors_preserve_ceph_error_categories() {
    use persistence_source::recovery_spool::RecoverySpoolError;

    let parser = CephMetadataError::from(RecoverySpoolError::InvalidData("invalid row".into()));
    assert!(matches!(parser, CephMetadataError::InvalidMetadata(_)));
    assert_eq!(parser.category(), ErrorCategory::Parser);
    let unsupported = CephMetadataError::from(RecoverySpoolError::Unsupported("limit".into()));
    assert!(matches!(
        unsupported,
        CephMetadataError::UnsupportedFeature(_)
    ));
    assert_eq!(unsupported.category(), ErrorCategory::Unsupported);
    let io = CephMetadataError::from(RecoverySpoolError::Io(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "denied",
    )));
    assert!(matches!(io, CephMetadataError::Io(_)));
    assert_eq!(io.category(), ErrorCategory::Io);
    let database = CephMetadataError::from(RecoverySpoolError::Database(
        persistence_sqlite::DbError::System("database".into()),
    ));
    assert!(matches!(database, CephMetadataError::Database(_)));
}
