use super::error::ParallelEnumError;
use super::ntfs;
use persistence_source::staging::StagingSession;

#[derive(Debug, Clone, Copy)]
pub struct NtfsEnumerationStats {
    pub file_count: u64,
    pub dir_count: u64,
    pub total_size: u64,
    pub directory_index_failures: u64,
}

pub fn enumerate_ntfs_reader_to_staging(
    conn: &mut StagingSession,
    reader: Box<dyn evidence_core::EvidenceReader>,
    data_source_id: &str,
    partition_index: usize,
    volume_offset: u64,
    cancel_token: &std::sync::atomic::AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<NtfsEnumerationStats, ParallelEnumError> {
    let stats = ntfs::enumerate_ntfs_reader_to_staging(
        conn,
        reader,
        data_source_id,
        partition_index,
        volume_offset,
        cancel_token,
        deadline_unix_ms,
        None,
    )?;
    Ok(NtfsEnumerationStats {
        file_count: stats.file_count,
        dir_count: stats.dir_count,
        total_size: stats.total_size,
        directory_index_failures: stats.directory_index_failures,
    })
}
