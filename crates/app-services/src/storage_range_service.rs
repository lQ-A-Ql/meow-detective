use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use domain::{
    structure::{ByteRange, ByteRangeError, OperationModelError},
    CaseId, DataSourceId,
};
use evidence_access::structure_access::{
    acquire_registered_scope, plan_registered_read_operations, RegisteredMappingError,
    TargetAccessError,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use transport::{
    dto::{StorageRangePlanDto, StorageRangePlanRequestDto},
    ErrorCategory, ServiceErrorCategory,
};

#[derive(Debug, thiserror::Error)]
pub enum StorageRangeServiceError {
    #[error("storage range source ID is empty")]
    EmptySourceId,
    #[error("storage range {field} must be decimal u64 text")]
    InvalidDecimal { field: &'static str },
    #[error("storage range length must be positive")]
    EmptyRange,
    #[error("storage range is invalid: {0}")]
    Range(#[from] ByteRangeError),
    #[error("storage range source does not belong to the active case")]
    SourceNotInCase,
    #[error("storage range source has no ready publication")]
    SourceNotReady,
    #[error("storage range database query failed: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("storage range mapping failed: {0}")]
    Mapping(#[from] RegisteredMappingError),
    #[error("storage range scope failed: {0}")]
    Scope(#[from] TargetAccessError),
    #[error("storage range scope validation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("storage range operation plan is invalid: {0}")]
    Plan(#[from] OperationModelError),
    #[error("storage range operation plan serialization failed: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("storage range planning was cancelled")]
    Cancelled,
}

impl ServiceErrorCategory for StorageRangeServiceError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::EmptySourceId
            | Self::InvalidDecimal { .. }
            | Self::EmptyRange
            | Self::Range(_)
            | Self::SourceNotReady => ErrorCategory::Validation,
            Self::SourceNotInCase => ErrorCategory::Security,
            Self::Database(error) => database_category(error),
            Self::Mapping(error) => mapping_category(error),
            Self::Scope(error) => access_category(error),
            Self::Io(error) => io_category(error),
            Self::Plan(_) | Self::Serialization(_) => ErrorCategory::Internal,
            Self::Cancelled => ErrorCategory::Cancelled,
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        Some(match self {
            Self::EmptySourceId => "A source ID is required",
            Self::InvalidDecimal { .. } => "Range values must be decimal u64 strings",
            Self::EmptyRange => "Range length must be positive",
            Self::Range(_) => "The requested range exceeds the source address space",
            Self::SourceNotInCase => "The source is unavailable in the active case",
            Self::SourceNotReady => "The source has no ready publication",
            Self::Cancelled => "The operation was cancelled",
            _ => "The storage range plan could not be generated",
        })
    }
}

pub fn get_storage_range_plan(
    connection: &rusqlite::Connection,
    case_root: &Path,
    active_case_id: &CaseId,
    request: &StorageRangePlanRequestDto,
    cancel: &AtomicBool,
) -> Result<StorageRangePlanDto, StorageRangeServiceError> {
    check_cancel(cancel)?;
    if request.source_id.trim().is_empty() {
        return Err(StorageRangeServiceError::EmptySourceId);
    }
    let range = ByteRange::new(
        decimal_u64(&request.start, "start")?,
        decimal_u64(&request.length, "length")?,
    )?;
    if range.is_empty() {
        return Err(StorageRangeServiceError::EmptyRange);
    }
    let transaction = connection
        .unchecked_transaction()
        .map_err(persistence_sqlite::DbError::from)?;
    let sources = DataSourceRepo::new(&transaction);
    let source_id = DataSourceId(request.source_id.clone());
    let storage = sources
        .find_storage(&source_id)?
        .ok_or(StorageRangeServiceError::SourceNotInCase)?;
    if sources.case_id(&source_id)? != *active_case_id {
        return Err(StorageRangeServiceError::SourceNotInCase);
    }
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Err(StorageRangeServiceError::SourceNotReady);
    }
    let revisions = SourceRevisionRepo::new(&transaction);
    let (source, content) = revisions.current(&active_case_id.0, &source_id.0)?;
    revisions.require_current(&source)?;
    range.validate(content.logical_size)?;
    let scope = acquire_registered_scope(&transaction, case_root, &source)?;
    scope.validate_full()?;
    check_cancel(cancel)?;
    let plan = plan_registered_read_operations(&transaction, case_root, &source, range, cancel)?;
    plan.validate()?;
    let plan_json = serde_json::to_string(&plan)?;
    revisions.require_current(&source)?;
    scope.validate_cached()?;
    check_cancel(cancel)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(StorageRangePlanDto {
        source_id: source.source_id,
        source_revision: source.revision.to_string(),
        plan_json,
    })
}

fn decimal_u64(value: &str, field: &'static str) -> Result<u64, StorageRangeServiceError> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(StorageRangeServiceError::InvalidDecimal { field });
    }
    value
        .parse()
        .map_err(|_| StorageRangeServiceError::InvalidDecimal { field })
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), StorageRangeServiceError> {
    if cancel.load(Ordering::Acquire) {
        return Err(StorageRangeServiceError::Cancelled);
    }
    Ok(())
}

fn database_category(error: &persistence_sqlite::DbError) -> ErrorCategory {
    if matches!(
        error,
        persistence_sqlite::DbError::SourceDependencyLimit { .. }
    ) {
        return ErrorCategory::Validation;
    }
    use persistence_sqlite::DbErrorCategory;
    match error.category() {
        DbErrorCategory::Io => ErrorCategory::Io,
        DbErrorCategory::Timeout => ErrorCategory::Timeout,
        DbErrorCategory::Cancelled => ErrorCategory::Cancelled,
        DbErrorCategory::Internal => ErrorCategory::Internal,
    }
}

fn io_category(error: &std::io::Error) -> ErrorCategory {
    match error.kind() {
        std::io::ErrorKind::Interrupted => ErrorCategory::Cancelled,
        std::io::ErrorKind::TimedOut => ErrorCategory::Timeout,
        std::io::ErrorKind::PermissionDenied => ErrorCategory::Security,
        _ => ErrorCategory::Io,
    }
}

fn access_category(error: &TargetAccessError) -> ErrorCategory {
    match error {
        TargetAccessError::Range(_) | TargetAccessError::Demand(_) => ErrorCategory::Validation,
        TargetAccessError::Collection(error) => error.category(),
        TargetAccessError::MdRaid(error) => error.category(),
        TargetAccessError::Io(error) => io_category(error),
        TargetAccessError::Database(error) => database_category(error),
        TargetAccessError::Cancelled => ErrorCategory::Cancelled,
        TargetAccessError::UnsupportedTarget => ErrorCategory::Unsupported,
    }
}

fn mapping_category(error: &RegisteredMappingError) -> ErrorCategory {
    match error {
        RegisteredMappingError::Resource(error) => transport::ServiceErrorCategory::category(error),
        RegisteredMappingError::Overflow => ErrorCategory::Internal,
        RegisteredMappingError::Range(_) | RegisteredMappingError::Ranges(_) => {
            ErrorCategory::Validation
        }
        RegisteredMappingError::Unsupported => ErrorCategory::Unsupported,
        RegisteredMappingError::Database(error) => database_category(error),
        RegisteredMappingError::Lvm(error) => error.category(),
        RegisteredMappingError::Md(error) => error.category(),
        RegisteredMappingError::Mapping(evidence_access::lvm::LvmRangePlanError::Plan(error)) => {
            error.category()
        }
        RegisteredMappingError::Access(error) => access_category(error),
        RegisteredMappingError::Io(error) => io_category(error),
        RegisteredMappingError::Cycle
        | RegisteredMappingError::MissingVersion
        | RegisteredMappingError::Changed
        | RegisteredMappingError::MissingInput
        | RegisteredMappingError::Mapping(evidence_access::lvm::LvmRangePlanError::Mapping(_))
        | RegisteredMappingError::MdRange(_)
        | RegisteredMappingError::Identity(_)
        | RegisteredMappingError::Operation(_)
        | RegisteredMappingError::View(_) => ErrorCategory::Parser,
    }
}
