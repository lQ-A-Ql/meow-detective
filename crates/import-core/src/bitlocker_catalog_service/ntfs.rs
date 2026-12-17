use domain::DataSourceId;
use evidence_access::file_service::EnumerationStats;
use evidence_core::{EvidenceReader, FileSystemDiagnostic, FileSystemDiagnosticKind};
use persistence_source::{
    staging::{CatalogMerge, EnumerationCounts, StagingRepo},
    SourceWriteAccess,
};
use std::{path::Path, sync::atomic::AtomicBool};

use super::BitLockerCatalogError;

#[allow(clippy::too_many_arguments)]
pub(super) fn enumerate(
    connection: &(impl SourceWriteAccess + ?Sized),
    workspace: &Path,
    id: &DataSourceId,
    partition: u32,
    name: &str,
    reader: Box<dyn EvidenceReader>,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<EnumerationStats, BitLockerCatalogError> {
    let mut staging = crate::staging::open_partition_staging(workspace, &id.0, partition as usize)?;
    crate::staging::reset_partition_staging(&mut staging)?;
    crate::staging::set_staging_meta(&staging, "status", "running")?;
    let stats = crate::parallel_enum::enumerate_ntfs_reader_to_staging(
        &mut staging,
        reader,
        &id.0,
        partition as usize,
        0,
        cancel,
        deadline_unix_ms,
    )?;
    drop(staging);
    super::active(cancel, deadline_unix_ms)?;
    let mut staging = crate::staging::open_partition_staging(workspace, &id.0, partition as usize)?;
    let mut catalog = CatalogMerge::new(connection, &id.0)?;
    catalog.append_partition(&staging, partition as usize, name, cancel)?;
    super::active(cancel, deadline_unix_ms)?;
    catalog.finish(cancel)?;
    super::active(cancel, deadline_unix_ms)?;
    StagingRepo::complete_enum(
        &mut staging,
        EnumerationCounts {
            file_count: stats.file_count,
            dir_count: stats.dir_count,
            total_size: stats.total_size,
        },
    )?;
    let diagnostics = if stats.directory_index_failures == 0 {
        vec![]
    } else {
        vec![FileSystemDiagnostic::new(
            FileSystemDiagnosticKind::DirectoryPartial,
            format!(
                "{} NTFS directory index(es) could not be read during MFT catalog backfill",
                stats.directory_index_failures,
            ),
        )]
    };
    Ok(EnumerationStats {
        file_count: stats.file_count,
        dir_count: stats.dir_count,
        total_size: stats.total_size,
        warnings: diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.clone())
            .collect(),
        diagnostics,
    })
}
