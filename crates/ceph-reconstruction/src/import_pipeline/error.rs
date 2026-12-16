use domain::error::{ErrorCategory, ServiceErrorCategory};
use source_kernel::resource_budget::ResourceError;

use super::BlueStoreOmapError;

#[derive(Debug, thiserror::Error)]
pub enum CephMetadataError {
    #[error("Ceph metadata evidence read failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Ceph metadata database operation failed: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("Ceph metadata decode failed: {0}")]
    Ceph(#[from] ceph_wire::CephWireError),
    #[error("Ceph RocksDB metadata decode failed: {0}")]
    RocksDb(#[source] rocksdb_wire::RocksDbWireError),
    #[error("Ceph BlueStore OMAP recovery failed: {0}")]
    Omap(#[from] BlueStoreOmapError),
    #[error("{0}")]
    InvalidMetadata(String),
    #[error("{0}")]
    UnsupportedFeature(String),
    #[error("Ceph metadata processing was cancelled")]
    Cancelled,
    #[error("SST evidence source read failed at offset {offset} for {length} bytes: {source}")]
    SourceRead {
        offset: u64,
        length: usize,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl CephMetadataError {
    pub fn invalid_metadata(reason: impl Into<String>) -> Self {
        Self::InvalidMetadata(reason.into())
    }

    pub fn unsupported_feature(reason: impl Into<String>) -> Self {
        Self::UnsupportedFeature(reason.into())
    }
}

impl From<persistence_source::recovery_spool::RecoverySpoolError> for CephMetadataError {
    fn from(error: persistence_source::recovery_spool::RecoverySpoolError) -> Self {
        use persistence_source::recovery_spool::RecoverySpoolError;

        match error {
            RecoverySpoolError::Io(error) => Self::Io(error),
            RecoverySpoolError::Database(error) => Self::Database(error),
            RecoverySpoolError::InvalidData(reason) => Self::InvalidMetadata(reason),
            RecoverySpoolError::Unsupported(reason) => Self::UnsupportedFeature(reason),
        }
    }
}

impl From<rocksdb_wire::RocksDbWireError> for CephMetadataError {
    fn from(error: rocksdb_wire::RocksDbWireError) -> Self {
        match error {
            rocksdb_wire::RocksDbWireError::SstInspectionCancelled => Self::Cancelled,
            rocksdb_wire::RocksDbWireError::SstSourceRead {
                offset,
                length,
                source,
            } => Self::SourceRead {
                offset,
                length,
                source,
            },
            error => Self::RocksDb(error),
        }
    }
}

impl ServiceErrorCategory for CephMetadataError {
    fn category(&self) -> ErrorCategory {
        if let Some(resource) = ResourceError::find(self) {
            return resource.category();
        }
        match self {
            Self::Io(error) => io_category(error),
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::Ceph(error) => ceph_category(error),
            Self::RocksDb(error) => rocksdb_category(error),
            Self::Omap(BlueStoreOmapError::LimitExceeded { .. }) => ErrorCategory::Unsupported,
            Self::Omap(_) | Self::InvalidMetadata(_) => ErrorCategory::Parser,
            Self::UnsupportedFeature(_) => ErrorCategory::Unsupported,
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::SourceRead { source, .. } => {
                if let Some(error) = source.downcast_ref::<Self>() {
                    return error.category();
                }
                if let Some(error) = source.downcast_ref::<std::io::Error>() {
                    return io_category(error);
                }
                ErrorCategory::Io
            }
        }
    }

    fn code(&self) -> Option<&'static str> {
        if let Some(resource) = ResourceError::find(self) {
            return resource.code();
        }
        match self {
            Self::Database(error) => ServiceErrorCategory::code(error),
            Self::Io(error)
                if error.get_ref().is_some_and(|cause| {
                    cause.is::<source_kernel::source_runtime::SourceInvalidated>()
                }) =>
            {
                Some("EVIDENCE_BINDING_CHANGED")
            }
            Self::SourceRead { source, .. } => source
                .downcast_ref::<Self>()
                .and_then(ServiceErrorCategory::code),
            _ => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::Database(error) => ServiceErrorCategory::recoverable(error),
            Self::SourceRead { source, .. } => source
                .downcast_ref::<Self>()
                .and_then(ServiceErrorCategory::recoverable),
            _ => None,
        }
    }

    fn safe_details(&self) -> Option<serde_json::Value> {
        if let Some(resource) = ResourceError::find(self) {
            return resource.safe_details();
        }
        match self {
            Self::Database(error) => ServiceErrorCategory::safe_details(error),
            Self::SourceRead { source, .. } => source
                .downcast_ref::<Self>()
                .and_then(ServiceErrorCategory::safe_details),
            _ => None,
        }
    }
}

fn io_category(error: &std::io::Error) -> ErrorCategory {
    if error
        .get_ref()
        .is_some_and(|cause| cause.is::<source_kernel::source_runtime::SourceInvalidated>())
    {
        return ErrorCategory::Validation;
    }
    match error.kind() {
        std::io::ErrorKind::Interrupted => ErrorCategory::Cancelled,
        std::io::ErrorKind::TimedOut => ErrorCategory::Timeout,
        _ => ErrorCategory::Io,
    }
}

fn ceph_category(error: &ceph_wire::CephWireError) -> ErrorCategory {
    match error {
        ceph_wire::CephWireError::LengthLimit { .. }
        | ceph_wire::CephWireError::UnknownBlueStoreBlobFlags { .. }
        | ceph_wire::CephWireError::UnknownBlueStoreChecksumType { .. }
        | ceph_wire::CephWireError::UnsupportedBlueStoreDencVersion { .. }
        | ceph_wire::CephWireError::UnsupportedCephFsMapVersion { .. }
        | ceph_wire::CephWireError::UnsupportedCephFsJournalVersion { .. }
        | ceph_wire::CephWireError::UnsupportedCephFsJournalStreamFormat { .. }
        | ceph_wire::CephWireError::UnsupportedCephFsInodeVersion { .. }
        | ceph_wire::CephWireError::UnsupportedCephFsDentryType { .. }
        | ceph_wire::CephWireError::UnsupportedCephFsLayoutVersion { .. } => {
            ErrorCategory::Unsupported
        }
        _ => ErrorCategory::Parser,
    }
}

fn rocksdb_category(error: &rocksdb_wire::RocksDbWireError) -> ErrorCategory {
    use rocksdb_wire::RocksDbWireError;

    match error {
        RocksDbWireError::UnsupportedWalCompressionRecord { .. }
        | RocksDbWireError::UnsupportedTrackedWalEdit { .. }
        | RocksDbWireError::UnknownMandatoryTag { .. }
        | RocksDbWireError::UnknownMandatoryCustomTag { .. }
        | RocksDbWireError::UnsupportedWriteBatchTag { .. }
        | RocksDbWireError::UnsupportedSstMagic { .. }
        | RocksDbWireError::UnsupportedSstFormatVersion { .. }
        | RocksDbWireError::UnsupportedSstChecksum { .. }
        | RocksDbWireError::UnsupportedSstCompression { .. }
        | RocksDbWireError::UnsupportedSstFeature { .. }
        | RocksDbWireError::UnsupportedSstEntryType { .. }
        | RocksDbWireError::SstStoredBlockLimit { .. }
        | RocksDbWireError::SstDecompressedBlockLimit { .. }
        | RocksDbWireError::SstAuxiliaryMetadataLimit { .. }
        | RocksDbWireError::SstEntryLimit { .. }
        | RocksDbWireError::SstCensusEntryLimit { .. }
        | RocksDbWireError::SstCensusDecompressedLimit { .. }
        | RocksDbWireError::SstKeyLengthLimit { .. }
        | RocksDbWireError::SstValueLengthLimit { .. }
        | RocksDbWireError::LatestStateVersionLimit { .. }
        | RocksDbWireError::LatestStateHistoryBytesLimit { .. }
        | RocksDbWireError::LatestStateMergeOperandLimit { .. }
        | RocksDbWireError::LatestStateResolvedValueLimit { .. } => ErrorCategory::Unsupported,
        RocksDbWireError::SstSourceRead { .. } => ErrorCategory::Io,
        RocksDbWireError::SstInspectionCancelled => ErrorCategory::Cancelled,
        _ => ErrorCategory::Parser,
    }
}
