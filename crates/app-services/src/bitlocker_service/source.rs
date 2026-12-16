use std::path::Path;
use std::sync::Arc;

use domain::{CaseId, DataSource, DataSourceId, DataSourceKind};
use evidence_access::partition_query_service::PartitionQueryRepo as PartitionRepo;
use evidence_core::{EvidenceReader, PartitionWindowReader};
use persistence_source::SourceReadSession;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_runtime::binding_for_scope;
use source_kernel::source_runtime::SourceReadScope;

use super::BitLockerServiceError;

pub struct BitLockerSource {
    pub(super) source: DataSource,
    pub(super) partition: evidence_access::partition_query_service::PartitionRecord,
    pub(super) case_id: CaseId,
    pub(super) scope: SourceReadScope,
    _source_conn: SourceReadSession,
    factory: evidence_core::SharedReaderFactory,
}

impl BitLockerSource {
    pub fn binding(&self) -> domain::structure::SourceBinding {
        binding_for_scope(&self.scope)
    }

    pub fn partition_index(&self) -> u32 {
        self.partition.partition_index
    }

    pub fn revision(&self) -> &domain::structure::SourceRevisionRef {
        self.scope.source()
    }

    pub fn validate(&self) -> Result<(), BitLockerServiceError> {
        self.scope
            .validate_cached()
            .map_err(BitLockerServiceError::EvidenceBinding)
    }

    pub(super) fn reader_factory(&self) -> evidence_core::SharedReaderFactory {
        self.factory.clone()
    }
}

pub fn open_source_read_only(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    revision: &domain::structure::SourceRevisionRef,
    partition_index: u32,
) -> Result<BitLockerSource, BitLockerServiceError> {
    let case_id = &CaseId(revision.case_id.clone());
    let data_source_id = &DataSourceId(revision.source_id.clone());
    let scope =
        evidence_access::structure_access::acquire_registered_scope(case_conn, case_root, revision)
            .map_err(|error| {
                BitLockerServiceError::EvidenceBinding(std::io::Error::other(error))
            })?;
    let source = DataSourceRepo::new(case_conn)
        .find_by_case(case_id)?
        .into_iter()
        .find(|candidate| candidate.id == *data_source_id)
        .ok_or_else(|| {
            BitLockerServiceError::Source(source_kernel::source_db::ReadySourceError::NotFound {
                case_id: case_id.0.clone(),
                data_source_id: data_source_id.0.clone(),
            })
        })?;
    validate_source_kind(&source.kind)?;
    let manager = source_kernel::source_db::SourceConnectionManager::new(case_root);
    let source_conn = manager.open_ready_read_only(case_conn, case_id, data_source_id)?;
    let partition = PartitionRepo::new(&source_conn)
        .find_by_data_source_and_index(&data_source_id.0, partition_index as usize)?
        .ok_or_else(|| BitLockerServiceError::PartitionNotFound {
            data_source_id: data_source_id.0.clone(),
            partition_index,
        })?;
    if !evidence_access::partition_capabilities::is_bitlocker_partition(&partition) {
        return Err(BitLockerServiceError::NotBitLocker { partition_index });
    }
    let factory = open_source_factory(case_conn, case_root, case_id, &source)?;
    scope
        .validate_full()
        .map_err(BitLockerServiceError::EvidenceBinding)?;
    Ok(BitLockerSource {
        source,
        partition,
        case_id: case_id.clone(),
        scope,
        _source_conn: source_conn,
        factory,
    })
}

pub(crate) fn open_partition_window(
    source: &BitLockerSource,
) -> Result<PartitionWindowReader, BitLockerServiceError> {
    source.validate()?;
    let reader = source
        .factory
        .open_reader()
        .map_err(BitLockerServiceError::EvidenceOpen)?;
    let reader = source
        .scope
        .wrap(reader)
        .map_err(BitLockerServiceError::EvidenceBinding)?;
    let length = (source.partition.length > 0).then_some(source.partition.length);
    PartitionWindowReader::new(reader, source.partition.offset, length)
        .map_err(BitLockerServiceError::InvalidWindow)
}

pub(crate) fn open_registered_plaintext(
    source: &BitLockerSource,
    case_id: &CaseId,
    registry: &std::sync::Arc<evidence_access::bitlocker_runtime::BitLockerUnlockRegistry>,
) -> Result<Box<dyn EvidenceReader>, BitLockerServiceError> {
    source.validate()?;
    let reader = source
        .factory
        .open_reader()
        .map_err(BitLockerServiceError::EvidenceOpen)?;
    let reader = source
        .scope
        .wrap(reader)
        .map_err(BitLockerServiceError::EvidenceBinding)?;
    let length = (source.partition.length > 0).then_some(source.partition.length);
    evidence_access::bitlocker_runtime::open_registered_bitlocker_volume(
        reader,
        source.partition.offset,
        length,
        &case_id.0,
        &source.source.id.0,
        source.partition.partition_index as usize,
        registry,
    )
    .map_err(Into::into)
}

pub(crate) fn probe_plaintext_filesystem(
    reader: &mut dyn EvidenceReader,
) -> Result<Option<String>, BitLockerServiceError> {
    let kind = evidence_access::datasource_service::read_boot_filesystem(reader, 0)
        .map_err(|error| BitLockerServiceError::CatalogState(error.to_string()))?;
    Ok(kind.map(|value| value.to_string()))
}

fn open_source_factory(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source: &DataSource,
) -> Result<evidence_core::SharedReaderFactory, BitLockerServiceError> {
    match &source.kind {
        DataSourceKind::NestedRange => {
            let factory =
                evidence_access::source_runtime::nested_range::NestedRangeFactory::for_source(
                    case_conn, case_root, case_id, &source.id,
                )
                .map_err(BitLockerServiceError::EvidenceOpen)?;
            Ok(Arc::new(factory))
        }
        DataSourceKind::E01 | DataSourceKind::Raw | DataSourceKind::LocalDisk => {
            evidence_access::source_runtime::open_factory(&source.source_path, &source.kind)
                .map_err(BitLockerServiceError::EvidenceOpen)
        }
        _ => Err(BitLockerServiceError::UnsupportedSourceKind {
            kind: source.kind.to_string(),
        }),
    }
}

pub(super) fn validate_source_kind(kind: &DataSourceKind) -> Result<(), BitLockerServiceError> {
    if matches!(
        kind,
        DataSourceKind::E01
            | DataSourceKind::Raw
            | DataSourceKind::LocalDisk
            | DataSourceKind::NestedRange
    ) {
        return Ok(());
    }
    Err(BitLockerServiceError::UnsupportedSourceKind {
        kind: kind.to_string(),
    })
}
