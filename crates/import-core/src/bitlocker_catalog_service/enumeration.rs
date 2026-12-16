use domain::{DataSourceId, FileEntryId};
use evidence_access::datasource_service::PartitionQueryRepo;
use evidence_access::file_service;
use evidence_access::file_service::EnumerationStats;
use evidence_core::{EvidenceReader, FileSystemReader};
use persistence_source::repositories::FileRepo;
use persistence_source::SourceReadAccess;
use persistence_source::SourceWriteAccess;
use std::{path::Path, sync::atomic::AtomicBool};

use super::{BitLockerCatalogError, BitLockerCatalogIdentity};

pub(super) fn partition_root(
    connection: &(impl SourceReadAccess + ?Sized),
    id: &DataSourceId,
    index: u32,
) -> Result<Option<(FileEntryId, bool)>, BitLockerCatalogError> {
    let repo = FileRepo::new(connection);
    let mut found = None;
    for entry in repo.find_roots(id)? {
        if repo.find_partition_index_by_id(&entry.id)? != Some(index as usize) {
            continue;
        }
        if found.is_some() {
            return Err(BitLockerCatalogError::PartitionRoot);
        }
        let placeholder = file_service::partition_placeholder_status(&entry).is_some();
        found = Some((entry.id, placeholder));
    }
    Ok(found)
}

pub(super) fn enumerate(
    connection: &(impl SourceWriteAccess + ?Sized),
    workspace: &Path,
    identity: &BitLockerCatalogIdentity,
    reader: Box<dyn EvidenceReader>,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<EnumerationStats, BitLockerCatalogError> {
    super::active(cancel, deadline_unix_ms)?;
    let id = DataSourceId(identity.capture.source.source_id.clone());
    let partition = PartitionQueryRepo::new(connection)
        .find_by_data_source_and_index(&id.0, identity.partition_index as usize)?
        .ok_or(BitLockerCatalogError::Identity)?;
    if partition.offset != identity.partition_offset
        || partition.length != identity.partition_length
    {
        return Err(BitLockerCatalogError::Identity);
    }
    let root = match partition_root(connection, &id, identity.partition_index)? {
        Some((root, true)) => root,
        Some((_, false)) => return Err(BitLockerCatalogError::PartitionRoot),
        None => file_service::insert_partition_placeholder_root(
            connection,
            &id,
            identity.partition_index as usize,
            &partition.name,
            "unlocked",
        )?,
    };
    let stats = if identity.filesystem == "NTFS" {
        super::ntfs::enumerate(
            connection,
            workspace,
            &id,
            identity.partition_index,
            &partition.name,
            reader,
            cancel,
            deadline_unix_ms,
        )?
    } else {
        let reader = open_filesystem(reader, &identity.filesystem)?;
        file_service::enumerate_partition_parallel_with_readers(
            connection,
            &root,
            vec![reader],
            &partition.name,
            None,
            Some(cancel),
            deadline_unix_ms,
        )?
    };
    super::active(cancel, deadline_unix_ms)?;
    if !PartitionQueryRepo::mark_catalog_ready(
        connection,
        &id.0,
        identity.partition_index,
        &identity.filesystem,
    )? {
        return Err(BitLockerCatalogError::Identity);
    }
    Ok(stats)
}

fn open_filesystem(
    reader: Box<dyn EvidenceReader>,
    filesystem: &str,
) -> Result<Box<dyn FileSystemReader + Send>, BitLockerCatalogError> {
    let kind = filesystem
        .parse::<evidence_access::datasource_service::ImageFilesystemKind>()
        .map_err(|_| BitLockerCatalogError::UnsupportedFilesystem)?;
    if !matches!(
        kind,
        evidence_access::datasource_service::ImageFilesystemKind::Fat
            | evidence_access::datasource_service::ImageFilesystemKind::Exfat
    ) {
        return Err(BitLockerCatalogError::UnsupportedFilesystem);
    }
    file_service::open_block_filesystem(kind, reader, 0, None)
        .map_err(|error| BitLockerCatalogError::Io(std::io::Error::other(error)))
}
