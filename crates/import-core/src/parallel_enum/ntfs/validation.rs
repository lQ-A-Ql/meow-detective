use super::super::error::ParallelEnumError;
use persistence_source::staging::{NtfsStagingRepo, StagingWriteAccess};

pub(in crate::parallel_enum) fn validate_mft_staging_shape(
    conn: &impl StagingWriteAccess,
    data_source_id: &str,
    partition_index: usize,
) -> Result<(), ParallelEnumError> {
    let (total, roots, orphans, reachable) = if NtfsStagingRepo::is_numeric(conn)? {
        NtfsStagingRepo::validate_paths(conn)?;
        NtfsStagingRepo::tree_shape(conn)?
    } else {
        NtfsStagingRepo::projected_tree_shape(conn, data_source_id, partition_index)?
    };
    if total > 0 && roots == 1 && orphans == 0 && reachable == total {
        return Ok(());
    }
    Err(ParallelEnumError::MftParams(format!(
        "MFT catalog tree is incomplete: total={total}, roots={roots}, reachable={reachable}, orphans={orphans}"
    )))
}
