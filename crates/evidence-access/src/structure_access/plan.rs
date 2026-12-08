use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use domain::{
    structure::{
        canonical_identity, ByteRange, ByteRangeSet, ReadDemand, ReadDemandError, ReadIntent,
        ReadPriority, ReadVerification, SourceRevisionRef, StructureAttemptRef,
    },
    DataSourceKind,
};
use evidence_core::EvidenceReader;
use serde::Serialize;

use super::VerifiedView;
use crate::{
    datasource_service::{CollectionPlanError, ImageCollectionPlan},
    mdraid::{mdraid_array_fingerprint, open_mdraid_reader, MdRaidArrayPlan, MdRaidPlanError},
};

pub enum AccessTarget<'a> {
    CollectionSource {
        collection: &'a ImageCollectionPlan,
        path: &'a Path,
        kind: &'a DataSourceKind,
    },
    MdRaid(&'a MdRaidArrayPlan),
}

pub struct TargetAccessRequest<'a> {
    pub target: AccessTarget<'a>,
    pub source_revision: SourceRevisionRef,
    pub ranges: Option<Vec<ByteRange>>,
    pub intent: ReadIntent,
    pub priority: ReadPriority,
    pub deadline_unix_ms: Option<u64>,
    pub reorderable: bool,
    pub consumers: Vec<String>,
    pub verification: ReadVerification,
    pub attempt: Option<StructureAttemptRef>,
}

#[derive(Debug, thiserror::Error)]
pub enum TargetAccessError {
    #[error("target range is invalid: {0}")]
    Range(#[from] domain::structure::ByteRangeSetError),
    #[error("read demand is invalid: {0}")]
    Demand(#[from] ReadDemandError),
    #[error("collection target is unavailable: {0}")]
    Collection(#[from] CollectionPlanError),
    #[error("MD target is unavailable: {0}")]
    MdRaid(#[from] MdRaidPlanError),
    #[error("target reader failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("target registration lookup failed: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("target access was cancelled")]
    Cancelled,
    #[error("target source kind is not supported by the registered access path")]
    UnsupportedTarget,
}

impl domain::error::ServiceErrorCategory for TargetAccessError {
    fn category(&self) -> domain::error::ErrorCategory {
        use domain::error::ErrorCategory;
        match self {
            Self::Range(_) | Self::Demand(_) => ErrorCategory::Validation,
            Self::Collection(error) => error.category(),
            Self::MdRaid(error) => error.category(),
            Self::Io(error) => match error.kind() {
                std::io::ErrorKind::Interrupted => ErrorCategory::Cancelled,
                std::io::ErrorKind::TimedOut => ErrorCategory::Timeout,
                std::io::ErrorKind::PermissionDenied => ErrorCategory::Security,
                _ => ErrorCategory::Io,
            },
            Self::Database(error) => match error.category() {
                persistence_sqlite::DbErrorCategory::Io => ErrorCategory::Io,
                persistence_sqlite::DbErrorCategory::Timeout => ErrorCategory::Timeout,
                persistence_sqlite::DbErrorCategory::Cancelled => ErrorCategory::Cancelled,
                persistence_sqlite::DbErrorCategory::Internal => ErrorCategory::Internal,
            },
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::UnsupportedTarget => ErrorCategory::Unsupported,
        }
    }
}

impl From<TargetAccessError> for MdRaidPlanError {
    fn from(error: TargetAccessError) -> Self {
        match error {
            TargetAccessError::MdRaid(error) => error,
            TargetAccessError::Collection(error) => Self::Collection(error),
            TargetAccessError::Io(error) => Self::Io(error),
            TargetAccessError::Database(error) => Self::Database(error),
            TargetAccessError::Cancelled => Self::Cancelled,
            TargetAccessError::Range(_) | TargetAccessError::Demand(_) => {
                Self::InvalidContentIdentity
            }
            TargetAccessError::UnsupportedTarget => Self::InvalidPublication,
        }
    }
}

pub struct TargetAccessPlan {
    pub(super) demand: ReadDemand,
    pub(super) reader: Box<dyn EvidenceReader>,
    pub(super) selected_plan: Option<std::sync::Arc<domain::structure::ReadOperationPlan>>,
}

impl TargetAccessPlan {
    pub fn demand(&self) -> &ReadDemand {
        &self.demand
    }

    pub fn operation_plan(&self) -> Option<&domain::structure::ReadOperationPlan> {
        self.selected_plan.as_deref()
    }
}

pub fn plan_target_access(
    request: TargetAccessRequest<'_>,
    cancel: &AtomicBool,
) -> Result<TargetAccessPlan, TargetAccessError> {
    check_cancel(cancel)?;
    source_kernel::source_runtime::range_view::check_active(cancel, request.deadline_unix_ms)?;
    let (fingerprint, reader) = open_target(request.target, cancel)?;
    let target_size = reader.info().size;
    let ranges = match request.ranges {
        Some(ranges) => ByteRangeSet::new(target_size, ranges)?,
        None => ByteRangeSet::full(target_size)?,
    };
    let demand = ReadDemand::new(
        request.source_revision,
        fingerprint,
        request.intent,
        ranges,
        request.priority,
        request.deadline_unix_ms,
        request.reorderable,
        request.consumers,
        request.verification,
    )?;
    let demand = match request.attempt {
        Some(attempt) => demand.with_attempt(attempt)?,
        None => demand,
    };
    Ok(TargetAccessPlan {
        demand,
        reader,
        selected_plan: None,
    })
}

pub fn open_verified_view(
    plan: TargetAccessPlan,
    cancel: &AtomicBool,
) -> Result<VerifiedView<'_>, TargetAccessError> {
    check_cancel(cancel)?;
    Ok(VerifiedView::new(
        plan.reader,
        plan.demand.ranges,
        cancel,
        plan.demand.deadline_unix_ms,
    )?)
}

fn open_target(
    target: AccessTarget<'_>,
    cancel: &AtomicBool,
) -> Result<(String, Box<dyn EvidenceReader>), TargetAccessError> {
    match target {
        AccessTarget::CollectionSource {
            collection,
            path,
            kind,
        } => {
            let content = collection.source_input(path, kind)?;
            #[derive(Serialize)]
            struct CollectionSourceIdentity<'a> {
                collection_fingerprint: &'a str,
                input_identity: &'a crate::source_runtime::collection_input::CollectionInput,
                source_path: &'a str,
            }
            let collection_fingerprint = collection.content_fingerprint();
            let fingerprint = match content {
                crate::source_runtime::collection_input::CollectionInput::PhysicalManifest(
                    content,
                ) => {
                    #[derive(Serialize)]
                    struct PhysicalIdentity<'a> {
                        collection_fingerprint: &'a str,
                        metadata_identity: &'a str,
                        source_path: &'a str,
                    }
                    let metadata_identity = content.metadata_identity();
                    canonical_identity(
                        "collection-source-v3",
                        &PhysicalIdentity {
                            collection_fingerprint: &collection_fingerprint,
                            metadata_identity: &metadata_identity,
                            source_path: &content.source_path,
                        },
                    )
                }
                crate::source_runtime::collection_input::CollectionInput::MappedVersion(_) => {
                    canonical_identity(
                        "collection-source-v4",
                        &CollectionSourceIdentity {
                            collection_fingerprint: &collection_fingerprint,
                            input_identity: content,
                            source_path: content.source_path(),
                        },
                    )
                }
            }
            .map_err(std::io::Error::other)?;
            let factory = collection.source_factory(path, kind, cancel)?;
            Ok((fingerprint, factory.open_reader_with_cancel(cancel)?))
        }
        AccessTarget::MdRaid(plan) => Ok((
            format!("mdraid-v2:{}", mdraid_array_fingerprint(plan)?),
            Box::new(open_mdraid_reader(plan, cancel)?),
        )),
    }
}

pub(super) fn check_cancel(cancel: &AtomicBool) -> Result<(), TargetAccessError> {
    if cancel.load(Ordering::Acquire) {
        return Err(TargetAccessError::Cancelled);
    }
    Ok(())
}
