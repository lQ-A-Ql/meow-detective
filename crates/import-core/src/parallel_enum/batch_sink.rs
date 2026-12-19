use super::error::ParallelEnumError;
use domain::{DataSourceId, FileEntryId};
use evidence_access::file_service::with_catalog_walk;
use evidence_access::file_service::WalkReader;
use evidence_access::file_service::WalkSettings;
use evidence_core::FileSystemReader;
use persistence_source::staging::{StagingSession, StagingWriteAccess};
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct EnumerationStats {
    pub(super) file_count: u64,
    pub(super) dir_count: u64,
    pub(super) total_size: u64,
    pub(super) directory_index_failures: u64,
}

pub(super) fn enumerate_fs_to_staging(
    conn: &mut StagingSession,
    fs: &dyn FileSystemReader,
    data_source_id: &str,
    partition_index: usize,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress: Option<&dyn Fn(u64, u64)>,
) -> Result<EnumerationStats, ParallelEnumError> {
    let root = fs.root()?;
    enumerate_catalog_to_staging(
        conn,
        WalkReader::Borrowed(fs),
        root.path,
        data_source_id,
        partition_index,
        cancel,
        deadline_unix_ms,
        progress,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn enumerate_catalog_to_staging(
    conn: &mut StagingSession,
    reader: WalkReader<'_>,
    root_path: String,
    data_source_id: &str,
    partition_index: usize,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress: Option<&dyn Fn(u64, u64)>,
) -> Result<EnumerationStats, ParallelEnumError> {
    use persistence_source::staging::StagingReadAccess;
    let database = conn.database_path().ok_or_else(|| {
        ParallelEnumError::Filesystem("Partition staging requires a workspace database".into())
    })?;
    let workspace = database
        .parent()
        .ok_or_else(|| ParallelEnumError::Filesystem("Staging workspace is missing".into()))?;
    let source = DataSourceId(data_source_id.into());
    let root_id = FileEntryId("staging-root".into());
    conn.with_deferred_tx(|transaction| {
        let (_, stats) = with_catalog_walk(
            WalkSettings {
                source: &source,
                root: root_id.clone(),
                root_path,
                workspace,
                cancel,
                deadline_unix_ms,
                progress,
            },
            reader,
            |walker| {
                let mut writer = transaction.file_writer()?;
                while let Some(mut batch) = walker.next_batch()? {
                    for entry in batch.iter_mut() {
                        if entry.parent_id.as_ref() == Some(&root_id) {
                            entry.parent_id = None;
                        }
                        writer.insert(partition_index, entry)?;
                    }
                }
                Ok(())
            },
        )?;
        if stats.incomplete_catalog_diagnostic_count() != 0 {
            return Err(ParallelEnumError::Filesystem(format!(
                "Filesystem catalog is incomplete: {}",
                stats.warnings.join("; ")
            )));
        }
        ParallelEnumError::check_active(cancel, deadline_unix_ms)?;
        Ok(EnumerationStats {
            file_count: stats.file_count,
            dir_count: stats.dir_count,
            total_size: stats.total_size,
            directory_index_failures: 0,
        })
    })
}

pub(super) use super::ntfs_sink::{insert_ntfs_index_entry, stage_mft_record};

#[cfg(test)]
#[path = "../../tests/unit/parallel_enum/batch_sink.rs"]
mod tests;
