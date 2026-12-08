use crate::import_pipeline::CephMetadataError;
use domain::error::{ErrorCategory, ServiceErrorCategory};

#[test]
fn classifies_unsupported_sst_features_separately_from_corruption() {
    let unsupported = CephMetadataError::from(
        rocksdb_wire::RocksDbWireError::UnsupportedSstFormatVersion { version: 6 },
    );
    assert_eq!(unsupported.category(), ErrorCategory::Unsupported);

    let corrupt = CephMetadataError::from(rocksdb_wire::RocksDbWireError::SstChecksumMismatch {
        offset: 1,
        expected: 2,
        actual: 3,
    });
    assert_eq!(corrupt.category(), ErrorCategory::Parser);

    let source_read = CephMetadataError::from(rocksdb_wire::RocksDbWireError::SstSourceRead {
        offset: 1,
        length: 2,
        source: Box::new(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)),
    });
    assert_eq!(source_read.category(), ErrorCategory::Io);

    let cancelled = CephMetadataError::from(rocksdb_wire::RocksDbWireError::SstInspectionCancelled);
    assert_eq!(cancelled.category(), ErrorCategory::Cancelled);
}

#[test]
fn classifies_all_sst_resource_limits_as_bounded_unsupported_capabilities() {
    let errors = [
        rocksdb_wire::RocksDbWireError::SstStoredBlockLimit { size: 2, limit: 1 },
        rocksdb_wire::RocksDbWireError::SstDecompressedBlockLimit { size: 2, limit: 1 },
        rocksdb_wire::RocksDbWireError::SstAuxiliaryMetadataLimit { total: 2, limit: 1 },
        rocksdb_wire::RocksDbWireError::SstEntryLimit { limit: 1 },
        rocksdb_wire::RocksDbWireError::SstCensusEntryLimit { limit: 1 },
        rocksdb_wire::RocksDbWireError::SstCensusDecompressedLimit { limit: 1 },
        rocksdb_wire::RocksDbWireError::SstKeyLengthLimit {
            length: 2,
            limit: 1,
        },
        rocksdb_wire::RocksDbWireError::SstValueLengthLimit {
            length: 2,
            limit: 1,
        },
    ];

    for error in errors {
        let expected = error.to_string();
        let mapped = CephMetadataError::from(error);
        assert_eq!(mapped.category(), ErrorCategory::Unsupported);
        assert!(matches!(mapped, CephMetadataError::RocksDb(_)));
        assert!(mapped.to_string().contains(&expected));
    }
}
