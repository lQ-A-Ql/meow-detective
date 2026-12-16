use super::{DigestContext, DigestExecution, DigestServiceError, DigestTarget};
use crate::file_service::{self, SourceReadContext};
use crate::hash_service::{EvidenceHashError, HashService};
use domain::evidence_task::{DigestAlgorithm, DigestScope, DigestStatus, EvidenceDigest};
use domain::{CaseId, DataSourceKind};
use persistence_sqlite::CaseReadAccess;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn execute_scope(
    context: DigestContext<'_>,
    scope: DigestScope,
    algorithm: DigestAlgorithm,
    target: &DigestTarget<'_>,
    execution: DigestExecution<'_>,
    read_scope: Option<&source_kernel::source_runtime::read_scope::SourceReadScope>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let case_conn = &context.connection;
    let case_id = context.case_id;
    let algorithm = map_algorithm(algorithm);
    match scope {
        DigestScope::ContainerFile => digest_container_file(
            case_conn,
            case_id,
            target.data_source_id,
            algorithm,
            execution,
        ),
        DigestScope::ContainerSet => digest_container_set(
            case_conn,
            case_id,
            target.data_source_id,
            algorithm,
            execution,
        ),
        DigestScope::File => {
            let file_id = target.file_id.ok_or(DigestServiceError::InvalidInput)?;
            digest_file(context, file_id, algorithm, execution, read_scope)
        }
        DigestScope::LogicalDisk => digest_logical_disk(
            case_conn,
            case_id,
            target.data_source_id,
            algorithm,
            execution,
        ),
        DigestScope::Partition => digest_partition(
            context,
            target.data_source_id,
            target.partition_index,
            algorithm,
            execution,
            read_scope,
        ),
        DigestScope::DerivedEvidence => digest_derived(
            case_conn,
            case_id,
            target.data_source_id,
            algorithm,
            execution,
        ),
    }
}

fn digest_container_file(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: Option<&str>,
    algorithm: infrastructure::hashing::HashAlgorithm,
    execution: DigestExecution<'_>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let source = super::load_source(case_conn, case_id, data_source_id)?;
    let mut file = std::fs::File::open(&source.source_path).map_err(|error| {
        DigestServiceError::Hash(EvidenceHashError::Io {
            operation: "open container",
            kind: error.kind(),
        })
    })?;
    let total = file
        .metadata()
        .map_err(|error| {
            DigestServiceError::Hash(EvidenceHashError::Io {
                operation: "inspect container",
                kind: error.kind(),
            })
        })?
        .len();
    let processed = AtomicU64::new(0);
    let digest = HashService::digest_reader(
        &mut file,
        algorithm,
        || execution.cancelled.load(Ordering::Acquire),
        |bytes| {
            processed.store(bytes, Ordering::Release);
            (execution.progress)(bytes, total);
        },
    )
    .map_err(|error| {
        DigestServiceError::Hash(EvidenceHashError::Io {
            operation: "read container file",
            kind: error.kind(),
        })
    })?
    .ok_or(DigestServiceError::Hash(EvidenceHashError::Cancelled))?;
    if processed.load(Ordering::Acquire) != total {
        return Err(short_read());
    }
    let byte_length = std::fs::metadata(&source.source_path)
        .map_err(|error| {
            DigestServiceError::Hash(EvidenceHashError::Io {
                operation: "inspect container file",
                kind: error.kind(),
            })
        })?
        .len();
    Ok(completed(
        DigestScope::ContainerFile,
        algorithm,
        digest,
        byte_length,
    ))
}

fn digest_container_set(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: Option<&str>,
    algorithm: infrastructure::hashing::HashAlgorithm,
    execution: DigestExecution<'_>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let source = super::load_source(case_conn, case_id, data_source_id)?;
    let result = HashService::hash_evidence_with_algorithm(
        Path::new(&source.source_path),
        &source.kind,
        algorithm,
        execution.cancelled,
        execution.progress,
    )
    .map_err(DigestServiceError::Hash)?;
    Ok(completed(
        DigestScope::ContainerSet,
        algorithm,
        result.digest,
        result.bytes_processed,
    ))
}

fn digest_logical_disk(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: Option<&str>,
    algorithm: infrastructure::hashing::HashAlgorithm,
    execution: DigestExecution<'_>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let source = super::load_source(case_conn, case_id, data_source_id)?;
    let result = HashService::hash_logical_evidence(
        Path::new(&source.source_path),
        &source.kind,
        algorithm,
        execution.cancelled,
        execution.progress,
    )
    .map_err(DigestServiceError::Hash)?;
    Ok(completed(
        DigestScope::LogicalDisk,
        algorithm,
        result.digest,
        result.bytes_processed,
    ))
}

fn digest_partition(
    context: DigestContext<'_>,
    data_source_id: Option<&str>,
    partition_index: Option<u32>,
    algorithm: infrastructure::hashing::HashAlgorithm,
    execution: DigestExecution<'_>,
    read_scope: Option<&source_kernel::source_runtime::read_scope::SourceReadScope>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let DigestContext {
        connection: case_view,
        case_root,
        case_id,
    } = context;
    let case_conn = &case_view;
    let source_id = data_source_id.ok_or(DigestServiceError::InvalidInput)?;
    let index = partition_index.ok_or(DigestServiceError::InvalidInput)? as usize;
    let source = super::load_source(case_conn, case_id, Some(source_id))?;
    let source_connection = crate::source_db::open_ready_source_read_only_by_id(
        case_conn,
        case_root,
        case_id,
        &domain::DataSourceId(source_id.to_owned()),
    )
    .map_err(|error| {
        DigestServiceError::Database(persistence_sqlite::DbError::System(error.to_string()))
    })?;
    let partition =
        crate::partition_query_service::PartitionQueryRepo::new(&source_connection.connection)
            .find_by_data_source_and_index(source_id, index)?
            .ok_or(DigestServiceError::NotFound)?;
    let reader = crate::datasource_service::open_evidence_reader(&source.source_path, &source.kind)
        .map_err(|error| {
            DigestServiceError::Hash(EvidenceHashError::Io {
                operation: "open partition reader",
                kind: error.kind(),
            })
        })?;
    let reader = match read_scope {
        Some(scope) => scope
            .wrap(reader)
            .map_err(|_| DigestServiceError::EvidenceChanged)?,
        None => reader,
    };
    let mut window =
        evidence_core::PartitionWindowReader::new(reader, partition.offset, Some(partition.length))
            .map_err(|error| {
                DigestServiceError::Hash(EvidenceHashError::Io {
                    operation: "open partition window",
                    kind: error.kind(),
                })
            })?;
    let processed = AtomicU64::new(0);
    let digest = HashService::digest_reader(
        &mut window,
        algorithm,
        || execution.cancelled.load(Ordering::Acquire),
        |amount| {
            processed.store(amount, Ordering::Release);
            (execution.progress)(amount, partition.length);
        },
    )
    .map_err(|error| {
        DigestServiceError::Hash(EvidenceHashError::Io {
            operation: "read partition",
            kind: error.kind(),
        })
    })?
    .ok_or(DigestServiceError::Hash(EvidenceHashError::Cancelled))?;
    if processed.load(Ordering::Acquire) != partition.length {
        return Err(short_read());
    }
    Ok(completed(
        DigestScope::Partition,
        algorithm,
        digest,
        partition.length,
    ))
}

fn digest_derived(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: Option<&str>,
    algorithm: infrastructure::hashing::HashAlgorithm,
    execution: DigestExecution<'_>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let source = super::load_source(case_conn, case_id, data_source_id)?;
    let result = match &source.kind {
        DataSourceKind::Raw | DataSourceKind::AndroidSparse | DataSourceKind::LocalDisk => {
            HashService::hash_logical_evidence(
                Path::new(&source.source_path),
                &source.kind,
                algorithm,
                execution.cancelled,
                execution.progress,
            )
        }
        _ => HashService::hash_evidence_with_algorithm(
            Path::new(&source.source_path),
            &source.kind,
            algorithm,
            execution.cancelled,
            execution.progress,
        ),
    }
    .map_err(DigestServiceError::Hash)?;
    Ok(completed(
        DigestScope::DerivedEvidence,
        algorithm,
        result.digest,
        result.bytes_processed,
    ))
}

fn digest_file(
    context: DigestContext<'_>,
    file_id: &str,
    algorithm: infrastructure::hashing::HashAlgorithm,
    execution: DigestExecution<'_>,
    read_scope: Option<&source_kernel::source_runtime::read_scope::SourceReadScope>,
) -> Result<EvidenceDigest, DigestServiceError> {
    let DigestContext {
        connection: case_view,
        case_root,
        case_id,
    } = context;
    let case_conn = &case_view;
    let (global_id, source_conn) =
        file_service::open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    let scope = read_scope.ok_or(DigestServiceError::InvalidInput)?.clone();
    let mut context = SourceReadContext::new_bound(&source_conn, case_conn, case_root, scope)?;
    let total = persistence_source::repositories::file_repo::FileRepo::new(&source_conn)
        .find_by_id(&global_id.local_id)?
        .ok_or(DigestServiceError::NotFound)?
        .size;
    let mut reader = file_service::open_file_content_by_id(&mut context, &global_id.local_id)?;
    let processed = AtomicU64::new(0);
    let digest = HashService::digest_reader(
        reader.as_mut(),
        algorithm,
        || execution.cancelled.load(Ordering::Acquire),
        |amount| {
            processed.store(amount, Ordering::Release);
            (execution.progress)(amount, total.unwrap_or_default());
        },
    )
    .map_err(|error| {
        DigestServiceError::Hash(EvidenceHashError::Io {
            operation: "read logical file",
            kind: error.kind(),
        })
    })?
    .ok_or(DigestServiceError::Hash(EvidenceHashError::Cancelled))?;
    if total.is_some_and(|total| total != processed.load(Ordering::Acquire)) {
        return Err(short_read());
    }
    Ok(completed(
        DigestScope::File,
        algorithm,
        digest,
        processed.load(Ordering::Acquire),
    ))
}

fn short_read() -> DigestServiceError {
    DigestServiceError::Hash(EvidenceHashError::Io {
        operation: "read complete digest input",
        kind: std::io::ErrorKind::UnexpectedEof,
    })
}

fn map_algorithm(algorithm: DigestAlgorithm) -> infrastructure::hashing::HashAlgorithm {
    match algorithm {
        DigestAlgorithm::Md5 => infrastructure::hashing::HashAlgorithm::Md5,
        DigestAlgorithm::Sha1 => infrastructure::hashing::HashAlgorithm::Sha1,
        DigestAlgorithm::Sha256 => infrastructure::hashing::HashAlgorithm::Sha256,
        DigestAlgorithm::Sm3 => infrastructure::hashing::HashAlgorithm::Sm3,
    }
}

fn completed(
    scope: DigestScope,
    algorithm: infrastructure::hashing::HashAlgorithm,
    value: String,
    byte_length: u64,
) -> EvidenceDigest {
    EvidenceDigest {
        scope,
        algorithm: match algorithm {
            infrastructure::hashing::HashAlgorithm::Md5 => DigestAlgorithm::Md5,
            infrastructure::hashing::HashAlgorithm::Sha1 => DigestAlgorithm::Sha1,
            infrastructure::hashing::HashAlgorithm::Sha256 => DigestAlgorithm::Sha256,
            infrastructure::hashing::HashAlgorithm::Sm3 => DigestAlgorithm::Sm3,
        },
        value,
        byte_length,
        status: DigestStatus::Completed,
    }
}
