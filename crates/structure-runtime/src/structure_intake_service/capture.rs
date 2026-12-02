use std::{
    fs::File,
    io,
    sync::atomic::{AtomicBool, Ordering},
};

use domain::{
    structure::{
        BootstrapPhysicalMember, CancellationScope, CapabilityKind, ConflictReason,
        MetadataFailure, SourceRevisionContent, SourceRevisionRef, StructureBootstrapSourceKind,
        TargetFailure,
    },
    DataSourceKind,
};
use evidence_access::source_runtime::{
    content::{ContentError, SourceContent},
    open_factory_with_cancel, SourceInvalidated,
};
use evidence_core::SharedReaderFactory;
use source_kernel::resource_budget::{global_pool, Resources};

use super::{locator::IntakeLocator, StructureIntakeServiceError};

pub(super) struct CapturedIntake {
    pub content: SourceContent,
    pub members: Vec<BootstrapPhysicalMember>,
    pub factory: SharedReaderFactory,
    pub revision_baseline: Option<(SourceRevisionRef, SourceRevisionContent)>,
}

pub(super) fn capture(
    locator: &IntakeLocator,
    revision_baseline: Option<(SourceRevisionRef, SourceRevisionContent)>,
    cancel: &AtomicBool,
    workers: usize,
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
    let capabilities = factory.capabilities();
    let workers = if capabilities.max_concurrent_readers == 1 {
        workers.min(1)
    } else {
        workers
    };
    let content = evidence_access::source_runtime::content::capture_from_factory_with_workers(
        &locator.source_path,
        &kind,
        &factory,
        cancel,
        workers,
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
    let members = physical_members(locator, &content, cancel)?;
    factory.validate_snapshot().map_err(snapshot_io)?;
    check_cancel(cancel)?;
    Ok(CapturedIntake {
        content,
        members,
        factory,
        revision_baseline,
    })
}

fn physical_members(
    locator: &IntakeLocator,
    content: &SourceContent,
    cancel: &AtomicBool,
) -> Result<Vec<BootstrapPhysicalMember>, StructureIntakeServiceError> {
    let paths = locator.snapshot.paths().collect::<Vec<_>>();
    if paths.is_empty() || paths.len() > domain::structure::MAX_BOOTSTRAP_PHYSICAL_MEMBERS {
        return Err(StructureIntakeServiceError::InvalidLocator);
    }
    if locator.definition.source_kind == StructureBootstrapSourceKind::RawFile {
        if paths.len() != 1
            || std::fs::metadata(paths[0]).map_err(input_io)?.len() != content.logical_size
        {
            return Err(input_changed());
        }
        return Ok(vec![BootstrapPhysicalMember {
            member_index: 0,
            byte_length: content.logical_size,
            sha256: content.logical_sha256.clone(),
        }]);
    }
    let mut members = Vec::with_capacity(paths.len());
    for (index, path) in paths.iter().enumerate() {
        check_cancel(cancel)?;
        let _budget = global_pool()
            .acquire(
                Resources {
                    bytes: 1024 * 1024,
                    handles: 1,
                    ..Default::default()
                },
                Some(cancel),
            )
            .map_err(|error| input_io(error.into_io()))?;
        let mut file = File::open(path).map_err(input_io)?;
        let byte_length = file.metadata().map_err(input_io)?.len();
        let mut processed = 0;
        let sha256 = infrastructure::hashing::sha256_reader_with_cancel(
            &mut file,
            || cancel.load(Ordering::Acquire),
            |bytes| processed = bytes,
        )
        .map_err(input_io)?
        .ok_or_else(cancelled)?;
        if processed != byte_length {
            return Err(input_changed());
        }
        members.push(BootstrapPhysicalMember {
            member_index: index as u32,
            byte_length,
            sha256,
        });
    }
    Ok(members)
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
        ContentError::ParallelReaderUnsupported => {
            StructureIntakeServiceError::Input(TargetFailure::UnsupportedFeature {
                capability: CapabilityKind::AcquiredBytes,
            })
        }
        ContentError::InvalidIdentity => {
            StructureIntakeServiceError::Input(TargetFailure::CorruptMetadata {
                reason: MetadataFailure::InvalidStructure,
            })
        }
        ContentError::InvalidWorkerCount => StructureIntakeServiceError::InvalidWorkerConfiguration,
        ContentError::WorkerPanicked => StructureIntakeServiceError::WorkerTerminated,
    }
}
