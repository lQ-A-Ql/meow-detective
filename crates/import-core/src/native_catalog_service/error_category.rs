use domain::error::{ErrorCategory, ServiceErrorCategory};
use evidence_access::structure_access as inspection;
use source_kernel::resources::ResourceError;

use super::NativeCatalogError;

impl ServiceErrorCategory for NativeCatalogError {
    fn category(&self) -> ErrorCategory {
        if let Some(resource) = ResourceError::find(self) {
            return resource.category();
        }
        match self {
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::Io(error) => match error.kind() {
                std::io::ErrorKind::Interrupted => ErrorCategory::Cancelled,
                std::io::ErrorKind::TimedOut => ErrorCategory::Timeout,
                _ => ErrorCategory::Io,
            },
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::File(error) => error.category(),
            Self::Resource(error) => error.category(),
            Self::Staging(error) => error.category(),
            Self::ParallelEnumeration(error) => error.category(),
            Self::Collection(error) => error.category(),
            Self::Probe(error) => error.category(),
            Self::Projection(error) => error.category(),
            Self::Publication(error) => error.category(),
            Self::ProcessingPublication(error) => error.category(),
            Self::Ceph(error) => error.category(),
            Self::Access(error) => error.category(),
            Self::Profile(error) => error.category(),
            Self::Published(error) => error.category(),
            Self::Fjall(persistence_source::store::StorageError::Cancelled) => {
                ErrorCategory::Cancelled
            }
            Self::Storage(persistence_source::runtime::StorageRuntimeError::Source(
                persistence_source::store::StorageError::Cancelled,
            )) => ErrorCategory::Cancelled,
            Self::Partition(crate::import_pipeline::partition::PartitionBuildError::Reader(
                error,
            ))
            | Self::Sparse(inspection::SparseImageError::Io(error))
            | Self::Content(evidence_access::source_runtime::ContentError::Io(error)) => {
                match error.kind() {
                    std::io::ErrorKind::Interrupted => ErrorCategory::Cancelled,
                    std::io::ErrorKind::TimedOut => ErrorCategory::Timeout,
                    _ => ErrorCategory::Io,
                }
            }
            Self::Content(evidence_access::source_runtime::ContentError::Cancelled) => {
                ErrorCategory::Cancelled
            }
            Self::Content(_)
            | Self::SourceChanged
            | Self::SourceIdentity
            | Self::AcquisitionIdentity
            | Self::CatalogResultChanged
            | Self::CatalogResultUnavailable
            | Self::ByteRange(_)
            | Self::Outcome(_)
            | Self::SourceOperationMismatch => ErrorCategory::Validation,
            Self::ObservationRequired
            | Self::DerivedSource
            | Self::UnsupportedSourceKind
            | Self::Platform(_) => ErrorCategory::Unsupported,
            Self::Sparse(_) | Self::InvalidNamespaceLocator => ErrorCategory::Parser,
            Self::TargetFailure(failure) => match failure {
                domain::structure::TargetFailure::Cancelled { .. } => ErrorCategory::Cancelled,
                domain::structure::TargetFailure::DeadlineExceeded => ErrorCategory::Timeout,
                domain::structure::TargetFailure::IoUnavailable => ErrorCategory::Io,
                domain::structure::TargetFailure::UnsupportedFeature { .. } => {
                    ErrorCategory::Unsupported
                }
                domain::structure::TargetFailure::CorruptMetadata { .. } => ErrorCategory::Parser,
                domain::structure::TargetFailure::ResourceLimit { .. }
                | domain::structure::TargetFailure::Conflicted { .. }
                | domain::structure::TargetFailure::MissingEvidence { .. }
                | domain::structure::TargetFailure::MissingCapabilities { .. }
                | domain::structure::TargetFailure::RequiredDependencyFailed => {
                    ErrorCategory::Validation
                }
            },
            _ => ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        if let Some(resource) = ResourceError::find(self) {
            return resource.code();
        }
        match self {
            Self::Profile(error) => error.code(),
            Self::Database(error) => error.code(),
            Self::File(error) => error.code(),
            Self::Probe(error) => error.code(),
            Self::Ceph(error) => error.code(),
            Self::Published(error) => error.code(),
            _ => None,
        }
    }

    fn safe_details(&self) -> Option<serde_json::Value> {
        if let Some(resource) = ResourceError::find(self) {
            return resource.safe_details();
        }
        match self {
            Self::Probe(error) => error.safe_details(),
            Self::Ceph(error) => error.safe_details(),
            Self::Published(error) => error.safe_details(),
            _ => None,
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        if let Some(resource) = ResourceError::find(self) {
            return resource.user_message();
        }
        match self {
            Self::Database(error) => error.user_message(),
            Self::Published(error) => error.user_message(),
            _ => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        if let Some(resource) = ResourceError::find(self) {
            return resource.recoverable();
        }
        match self {
            Self::Database(error) => error.recoverable(),
            Self::Published(error) => error.recoverable(),
            _ => None,
        }
    }

    fn suggestion(&self) -> Option<&'static str> {
        if let Some(resource) = ResourceError::find(self) {
            return resource.suggestion();
        }
        match self {
            Self::Database(error) => error.suggestion(),
            Self::Published(error) => error.suggestion(),
            _ => None,
        }
    }
}

impl NativeCatalogError {
    pub(crate) fn persistence_code(&self) -> &'static str {
        self.code().unwrap_or(match self.category() {
            ErrorCategory::Cancelled => "CANCELLED",
            ErrorCategory::Timeout => "TIMEOUT",
            ErrorCategory::Io => "IO",
            ErrorCategory::Parser => "PARSER",
            ErrorCategory::Unsupported => "UNSUPPORTED",
            ErrorCategory::Validation => "VALIDATION",
            ErrorCategory::Security => "SECURITY",
            ErrorCategory::External => "EXTERNAL",
            ErrorCategory::Internal => "INTERNAL",
        })
    }
}
