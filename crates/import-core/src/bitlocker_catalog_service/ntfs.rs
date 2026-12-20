use domain::DataSourceId;
use evidence_access::file_service::EnumerationStats;
use evidence_core::{EvidenceReader, FileSystemDiagnostic, FileSystemDiagnosticKind};
use persistence_source::SourceWriteAccess;
use std::sync::atomic::AtomicBool;

use super::BitLockerCatalogError;

pub(super) fn enumerate(
    connection: &(impl SourceWriteAccess + ?Sized),
    id: &DataSourceId,
    partition: u32,
    name: &str,
    reader: Box<dyn EvidenceReader>,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<EnumerationStats, BitLockerCatalogError> {
    let prepared = crate::parallel_enum::from_reader(reader, partition, cancel, deadline_unix_ms)?;
    let (file_count, dir_count, total_size, directory_index_failures) = prepared.counts();
    super::active(cancel, deadline_unix_ms)?;
    let mut catalog = crate::staging::catalog_merge(connection, &id.0)?;
    prepared.append(&mut catalog, &id.0, name, cancel, deadline_unix_ms)?;
    super::active(cancel, deadline_unix_ms)?;
    catalog.finish(cancel)?;
    super::active(cancel, deadline_unix_ms)?;
    let diagnostics = if directory_index_failures == 0 {
        vec![]
    } else {
        vec![FileSystemDiagnostic::new(
            FileSystemDiagnosticKind::DirectoryPartial,
            format!(
                "{} NTFS directory index(es) could not be read during MFT catalog backfill",
                directory_index_failures,
            ),
        )]
    };
    Ok(EnumerationStats {
        file_count,
        dir_count,
        total_size,
        warnings: diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.clone())
            .collect(),
        diagnostics,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/bitlocker_ntfs_catalog.rs"]
mod tests;
