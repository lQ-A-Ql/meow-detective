//! Case-scoped evidence digest use case.
use crate::file_service;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::evidence_task::{DigestAlgorithm, DigestScope, EvidenceDigest};
use domain::{CaseId, DataSourceId};
use persistence_sqlite::repositories::CapturedEvidenceDigest;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::EvidenceDigestRecord;
use persistence_sqlite::repositories::EvidenceDigestRepo;
use persistence_sqlite::{CaseReadAccess, CaseReadView, CaseWriteSession};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
mod classification;
mod executor;
mod identity;
mod results;

pub use crate::hash_service::{
    e01_segment_index, EvidenceHashError, EvidenceHashResult, HashService,
};
pub use identity::{snapshot as digest_identity_snapshot, snapshot_files, DigestIdentity};
pub use results::list as list_digest_results;
#[derive(Debug, thiserror::Error)]
pub enum DigestServiceError {
    #[error("evidence changed during digest calculation")]
    EvidenceChanged,
    #[error("digest database operation failed")]
    Database(#[source] persistence_sqlite::DbError),
    #[error("digest target was not found")]
    NotFound,
    #[error("digest scope is not supported by the active evidence reader")]
    Unsupported,
    #[error("digest target is invalid")]
    InvalidInput,
    #[error("digest file read failed")]
    File(#[source] file_service::FileServiceError),
    #[error("digest computation failed")]
    Hash(#[source] EvidenceHashError),
}
pub struct DigestTarget<'a> {
    pub data_source_id: Option<&'a str>,
    pub file_id: Option<&'a str>,
    pub partition_index: Option<u32>,
}
#[derive(Clone, Copy)]
struct DigestContext<'a> {
    pub connection: CaseReadView<'a>,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
}
#[derive(Clone, Copy)]
pub struct DigestExecution<'a> {
    pub cancelled: &'a AtomicBool,
    pub progress: &'a (dyn Fn(u64, u64) + Sync),
}
impl From<persistence_sqlite::DbError> for DigestServiceError {
    fn from(error: persistence_sqlite::DbError) -> Self {
        classification::database(error)
    }
}
impl From<file_service::FileServiceError> for DigestServiceError {
    fn from(error: file_service::FileServiceError) -> Self {
        classification::file(error)
    }
}
impl From<std::io::Error> for DigestServiceError {
    fn from(error: std::io::Error) -> Self {
        classification::io(error)
    }
}

impl ServiceErrorCategory for DigestServiceError {
    fn code(&self) -> Option<&'static str> {
        match self {
            Self::EvidenceChanged => Some("evidence_changed"),
            _ => None,
        }
    }
    fn user_message(&self) -> Option<&'static str> {
        match self {
            Self::EvidenceChanged => {
                Some("Evidence changed; refresh the directory and select the evidence again")
            }
            _ => Some("Evidence digest operation failed"),
        }
    }
    fn recoverable(&self) -> Option<bool> {
        matches!(self, Self::EvidenceChanged).then_some(true)
    }
    fn suggestion(&self) -> Option<&'static str> {
        matches!(self, Self::EvidenceChanged)
            .then_some("Refresh the directory and select the evidence again before retrying")
    }
    fn category(&self) -> ErrorCategory {
        match self {
            Self::Database(_) | Self::File(file_service::FileServiceError::Io(_)) => {
                ErrorCategory::Io
            }
            Self::File(error) => error.category(),
            Self::Hash(EvidenceHashError::Io { .. }) => ErrorCategory::Io,
            Self::Hash(EvidenceHashError::Cancelled) => ErrorCategory::Cancelled,
            Self::Hash(EvidenceHashError::EvidenceChanged) => ErrorCategory::Security,
            Self::Hash(EvidenceHashError::Unsupported)
            | Self::Hash(EvidenceHashError::DirectoryEntryLimit)
            | Self::Unsupported => ErrorCategory::Unsupported,
            Self::NotFound | Self::InvalidInput => ErrorCategory::Validation,
            Self::EvidenceChanged => ErrorCategory::Security,
        }
    }
}
/// Calculates one digest against an active case without exposing a host path.
///
/// The command layer runs this use case on a blocking worker. Scope support is
/// deliberately explicit: unsupported scopes return a typed error rather than
/// falling back to a potentially misleading source hash.
pub fn calculate_evidence_digest(
    case_conn: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    scope: DigestScope,
    algorithm: DigestAlgorithm,
    target: DigestTarget<'_>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let cancelled = AtomicBool::new(false);
    calculate_evidence_digest_with_cancel(
        case_conn,
        case_root,
        case_id,
        scope,
        algorithm,
        target,
        DigestExecution {
            cancelled: &cancelled,
            progress: &|_, _| {},
        },
    )
}
/// Calculates a digest while allowing a task manager to cancel the read and
/// observe byte progress. The `LogicalDisk` scope hashes the validated logical
/// reader bytes; container bytes remain available through `ContainerSet`.
pub fn calculate_evidence_digest_with_cancel(
    case_conn: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    scope: DigestScope,
    algorithm: DigestAlgorithm,
    target: DigestTarget<'_>,
    execution: DigestExecution<'_>,
) -> Result<EvidenceDigest, DigestServiceError> {
    calculate_with_scope(
        case_conn, case_root, case_id, scope, algorithm, target, execution, None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn calculate_evidence_digest_with_scope(
    case_session: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    scope: DigestScope,
    algorithm: DigestAlgorithm,
    target: DigestTarget<'_>,
    execution: DigestExecution<'_>,
    read_scope: &source_kernel::source_runtime::SourceReadScope,
) -> Result<EvidenceDigest, DigestServiceError> {
    calculate_with_scope(
        case_session,
        case_root,
        case_id,
        scope,
        algorithm,
        target,
        execution,
        Some(read_scope),
    )
}

#[allow(clippy::too_many_arguments)]
fn calculate_with_scope(
    case_session: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    scope: DigestScope,
    algorithm: DigestAlgorithm,
    target: DigestTarget<'_>,
    execution: DigestExecution<'_>,
    read_scope: Option<&source_kernel::source_runtime::SourceReadScope>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let context = DigestContext {
        connection: case_session.read(),
        case_root,
        case_id,
    };
    let case_conn = &context.connection;
    if let Some(scope) = read_scope {
        scope
            .validate_full()
            .map_err(|_| DigestServiceError::EvidenceChanged)?;
    }
    let identity = identity::snapshot(case_conn, case_root, case_id, &target)?;
    if !identity.capture_matches_input {
        return Err(DigestServiceError::EvidenceChanged);
    }
    if read_scope.is_some_and(|scope| scope.source() != &identity.capture.source) {
        return Err(DigestServiceError::EvidenceChanged);
    }
    let owned_scope =
        if read_scope.is_none() && matches!(scope, DigestScope::File | DigestScope::Partition) {
            Some(crate::source_runtime::content::acquire_catalog_scope(
                case_conn,
                case_root,
                &identity.capture.source,
            )?)
        } else {
            None
        };
    let read_scope = read_scope.or(owned_scope.as_ref());
    let result = executor::execute_scope(context, scope, algorithm, &target, execution, read_scope);
    if execution.cancelled.load(Ordering::Acquire) {
        return Err(DigestServiceError::Hash(EvidenceHashError::Cancelled));
    }
    let after = identity::snapshot(case_conn, case_root, case_id, &target);
    if after.as_ref().is_ok_and(|after| {
        !after.capture_matches_input
            || after.revision != identity.revision
            || after.capture != identity.capture
    }) {
        return Err(DigestServiceError::EvidenceChanged);
    }
    if let Ok(digest) = &result {
        after?;
        if let Some(scope) = read_scope {
            scope
                .validate_full()
                .map_err(|_| DigestServiceError::EvidenceChanged)?;
        }
        let record = EvidenceDigestRecord {
            case_id: case_id.0.clone(),
            scope: format!("{:?}", digest.scope),
            algorithm: digest.algorithm.label().to_string(),
            data_source_id: Some(identity.source_id),
            file_id: identity.file_id,
            partition_index: target.partition_index,
            value: digest.value.clone(),
            byte_length: digest.byte_length,
            status: "completed".into(),
            source_revision: identity.revision,
        };
        publish_captured(
            case_session,
            read_scope,
            CapturedEvidenceDigest {
                capture: identity.capture,
                digest: record,
            },
        )?;
    }
    result
}

fn publish_captured(
    session: &mut CaseWriteSession,
    scope: Option<&source_kernel::source_runtime::SourceReadScope>,
    record: CapturedEvidenceDigest,
) -> Result<(), DigestServiceError> {
    let publish = |owner: &mut CaseWriteSession| {
        EvidenceDigestRepo::new(owner)
            .publish_captured(&record)
            .map(|_| ())
            .map_err(Into::into)
    };
    match scope {
        Some(scope) => scope.with_case_fence(session, publish),
        None => publish(session),
    }
}

pub fn current_logical_disk_sha256(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &str,
) -> Result<Option<String>, DigestServiceError> {
    load_source(case_conn, case_id, Some(data_source_id))?;
    let record = EvidenceDigestRepo::new(case_conn)
        .list(case_id.0.as_str(), data_source_id, None, None)?
        .into_iter()
        .find(|record| {
            record.scope == "LogicalDisk"
                && record.algorithm == "sha256"
                && record.status == "completed"
        });
    let Some(record) = record else {
        return Ok(None);
    };
    let target = DigestTarget {
        data_source_id: Some(data_source_id),
        file_id: None,
        partition_index: None,
    };
    let identity = identity::snapshot(case_conn, case_root, case_id, &target)?;
    Ok((record.source_revision == identity.revision).then_some(record.value))
}

fn load_source(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: Option<&str>,
) -> Result<domain::DataSource, DigestServiceError> {
    let id = DataSourceId(
        data_source_id
            .filter(|value| !value.trim().is_empty())
            .ok_or(DigestServiceError::InvalidInput)?
            .to_string(),
    );
    DataSourceRepo::new(case_conn)
        .find_by_case(case_id)?
        .into_iter()
        .find(|source| source.id == id)
        .ok_or(DigestServiceError::NotFound)
}
#[cfg(test)]
#[path = "../tests/unit/digest_service.rs"]
mod tests;
