use super::super::error::ParallelEnumError;
use persistence_source::staging::{NtfsStagingRepo, StagingWriteAccess};

pub(in crate::parallel_enum) fn validate_mft_staging_shape(
    conn: &impl StagingWriteAccess,
) -> Result<(), ParallelEnumError> {
    if !NtfsStagingRepo::is_numeric(conn)? {
        return Err(ParallelEnumError::MftParams(
            "MFT catalog is not using numeric staging".into(),
        ));
    }
    NtfsStagingRepo::validate_paths(conn)?;
    let (total, roots, orphans, reachable) = NtfsStagingRepo::tree_shape(conn)?;
    if total > 0 && roots == 1 && orphans == 0 && reachable == total {
        return Ok(());
    }
    Err(ParallelEnumError::MftParams(format!(
        "MFT catalog tree is incomplete: total={total}, roots={roots}, reachable={reachable}, orphans={orphans}"
    )))
}
