use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

use domain::{
    structure::{
        CancellationScope, CapabilityKind, ConflictReason, MetadataFailure, SourceRevisionContent,
        SourceRevisionRef, StructureBootstrapSourceKind, TargetFailure,
    },
    DataSourceKind,
};
use evidence_access::source_runtime::open_factory_with_cancel;
use evidence_access::source_runtime::ContentError;
use evidence_access::source_runtime::SourceContent;
use evidence_core::SharedReaderFactory;
use source_kernel::resources::ResourceError;
use source_kernel::source_runtime::SourceInvalidated;

use super::{locator::IntakeLocator, StructureIntakeServiceError};

pub(super) struct CapturedIntake {
    pub content: SourceContent,
    pub factory: SharedReaderFactory,
    pub revision_baseline: Option<(SourceRevisionRef, SourceRevisionContent)>,
}

pub(super) fn capture(
    locator: &IntakeLocator,
    revision_baseline: Option<(SourceRevisionRef, SourceRevisionContent)>,
    cancel: &AtomicBool,
) -> Result<CapturedIntake, StructureIntakeServiceError> {
    check_cancel(cancel)?;
    locator.validate_metadata_snapshot()?;
    let kind = locator.kind();
    let factory =
        open_factory_with_cancel(&locator.source_path, &kind, cancel).map_err(input_io)?;
    locator.validate_factory_snapshot(&factory)?;
    let reader = factory.open_reader_with_cancel(cancel).map_err(input_io)?;
    let actual = match reader.info().kind.as_str() {
        "raw" => StructureBootstrapSourceKind::RawFile,
        "vmdk" => StructureBootstrapSourceKind::FlatVmdk,
        _ => StructureBootstrapSourceKind::VirtualDiskFile,
    };
    if kind == DataSourceKind::Raw && locator.definition.source_kind != actual {
        return Err(StructureIntakeServiceError::UnsupportedSource {
            kind: StructureBootstrapSourceKind::RawFile,
        });
    }
    drop(reader);
    let content = evidence_access::source_runtime::capture_source_content_factory(
        &locator.source_path,
        &kind,
        &factory,
        cancel,
    )
    .map_err(content_error)?;
    if (kind == DataSourceKind::E01 && content.logical_size == 0)
        || content.logical_size != factory.logical_size()
    {
        return Err(StructureIntakeServiceError::Input(
            TargetFailure::CorruptMetadata {
                reason: MetadataFailure::InvalidStructure,
            },
        ));
    }
    factory.validate_snapshot().map_err(snapshot_io)?;
    check_cancel(cancel)?;
    Ok(CapturedIntake {
        content,
        factory,
        revision_baseline,
    })
}

pub(super) fn check_cancel(cancel: &AtomicBool) -> Result<(), StructureIntakeServiceError> {
    if cancel.load(Ordering::Acquire) {
        return Err(cancelled());
    }
    Ok(())
}

pub(super) fn input_changed() -> StructureIntakeServiceError {
    StructureIntakeServiceError::Input(TargetFailure::Conflicted {
        reason: ConflictReason::InputChanged,
    })
}

pub(super) fn snapshot_io(error: io::Error) -> StructureIntakeServiceError {
    if error.kind() == io::ErrorKind::InvalidData {
        input_changed()
    } else {
        input_io(error)
    }
}

pub(super) fn input_io(error: io::Error) -> StructureIntakeServiceError {
    if let Some(ResourceError::Busy) = ResourceError::find(&error) {
        return StructureIntakeServiceError::Resource(ResourceError::Busy);
    }
    if let Some(ResourceError::Limit {
        resource,
        required,
        limit,
    }) = ResourceError::find(&error)
    {
        return StructureIntakeServiceError::Input(TargetFailure::ResourceLimit {
            resource: *resource,
            required: *required,
            limit: *limit,
        });
    }
    let failure = if error
        .get_ref()
        .is_some_and(|error| error.is::<SourceInvalidated>())
    {
        TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        }
    } else {
        match error.kind() {
            io::ErrorKind::Interrupted => return cancelled(),
            io::ErrorKind::UnexpectedEof => TargetFailure::CorruptMetadata {
                reason: MetadataFailure::Truncated,
            },
            io::ErrorKind::InvalidData => TargetFailure::CorruptMetadata {
                reason: MetadataFailure::InvalidStructure,
            },
            io::ErrorKind::Unsupported => TargetFailure::UnsupportedFeature {
                capability: CapabilityKind::AcquiredBytes,
            },
            io::ErrorKind::TimedOut => TargetFailure::DeadlineExceeded,
            io::ErrorKind::NotFound
            | io::ErrorKind::PermissionDenied
            | io::ErrorKind::WouldBlock => TargetFailure::IoUnavailable,
            kind => {
                return StructureIntakeServiceError::SourceIo {
                    kind,
                    source: error,
                }
            }
        }
    };
    StructureIntakeServiceError::Input(failure)
}

fn cancelled() -> StructureIntakeServiceError {
    StructureIntakeServiceError::Input(TargetFailure::Cancelled {
        scope: CancellationScope::Source,
    })
}

fn content_error(error: ContentError) -> StructureIntakeServiceError {
    match error {
        ContentError::Io(error) => input_io(error),
        ContentError::Changed => input_changed(),
        ContentError::Cancelled => cancelled(),
        ContentError::InvalidIdentity => {
            StructureIntakeServiceError::Input(TargetFailure::CorruptMetadata {
                reason: MetadataFailure::InvalidStructure,
            })
        }
    }
}
