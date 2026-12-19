use super::super::batch_sink::EnumerationStats;
use super::super::error::ParallelEnumError;
use evidence_access::structure_access::MftRecord;
use evidence_access::structure_access::NtfsReader;
use persistence_source::staging::{NtfsStagingRepo, StagingWriteAccess};
use std::collections::HashMap;

#[derive(Default)]
pub(in crate::parallel_enum) struct ExternalFileSizes {
    candidates: HashMap<u64, u64>,
}

impl ExternalFileSizes {
    pub(in crate::parallel_enum) fn track(&mut self, record: &MftRecord) {
        if record.has_attribute_list && !record.is_dir {
            self.candidates
                .entry(record.record_number)
                .or_insert(record.size);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::parallel_enum) fn reconcile(
        &self,
        conn: &impl StagingWriteAccess,
        ntfs: &NtfsReader,
        data_source_id: &str,
        partition_index: usize,
        stats: &mut EnumerationStats,
        cancel: &std::sync::atomic::AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> Result<(), ParallelEnumError> {
        let mut candidates = self.candidates.iter().collect::<Vec<_>>();
        candidates.sort_by_key(|(inode, _)| **inode);
        for (&inode, &catalog_size) in candidates {
            ParallelEnumError::check_active(cancel, deadline_unix_ms)?;
            let authoritative_size = match ntfs.file_size_by_inode(inode) {
                Ok(Some(size)) => size,
                Ok(None) => continue,
                Err(error) => {
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted
                    ) {
                        return Err(ParallelEnumError::Io(error));
                    }
                    NtfsStagingRepo::set_size(conn, inode, None)?;
                    stats.total_size = stats.total_size.saturating_sub(catalog_size);
                    tracing::warn!(
                        inode,
                        %error,
                        "NTFS external $DATA identity failed validation; stream size is unknown"
                    );
                    continue;
                }
            };
            apply_authoritative_size(
                conn,
                data_source_id,
                partition_index,
                inode,
                catalog_size,
                authoritative_size,
                stats,
            )?;
        }
        Ok(())
    }
}

pub(in crate::parallel_enum) fn apply_authoritative_size(
    conn: &impl StagingWriteAccess,
    _data_source_id: &str,
    _partition_index: usize,
    inode: u64,
    catalog_size: u64,
    authoritative_size: u64,
    stats: &mut EnumerationStats,
) -> persistence_sqlite::DbResult<bool> {
    if catalog_size == authoritative_size {
        return Ok(false);
    }
    let changed = NtfsStagingRepo::set_size(conn, inode, Some(authoritative_size))?;
    if changed {
        stats.total_size = stats
            .total_size
            .saturating_sub(catalog_size)
            .saturating_add(authoritative_size);
    }
    Ok(changed)
}
