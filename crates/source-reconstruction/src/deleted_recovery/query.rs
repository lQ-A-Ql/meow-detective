use std::path::Path;

use super::{mapping, DeletedRecoveryError};
use domain::{
    deleted_recovery::{DeletedRecoveryHashSearch, DeletedRecoveryPage, RecoveryHashAlgorithm},
    CaseId, DataSourceId,
};
use persistence_source::repositories::DeletedRecoveryHashAlgorithm;
use persistence_source::repositories::DeletedRecoveryRepo;

const HASH_SEARCH_LIMIT: u32 = 100;

pub fn list_deleted_recoveries(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    partition_index: u32,
    offset: u64,
    limit: u32,
) -> Result<DeletedRecoveryPage, DeletedRecoveryError> {
    let source = source_kernel::source_db::open_ready_source_read_only_by_id(
        case_conn,
        case_root,
        case_id,
        data_source_id,
    )?;
    let page = DeletedRecoveryRepo::new(&source.connection)
        .list_page(&data_source_id.0, partition_index, offset, limit)?
        .ok_or_else(|| DeletedRecoveryError::NotFound {
            data_source_id: data_source_id.0.clone(),
            partition_index,
        })?;
    mapping::page(page)
}

pub fn search_deleted_recoveries_by_hash(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    algorithm: RecoveryHashAlgorithm,
    normalized_hash: &str,
) -> Result<DeletedRecoveryHashSearch, DeletedRecoveryError> {
    let source = source_kernel::source_db::open_ready_source_read_only_by_id(
        case_conn,
        case_root,
        case_id,
        data_source_id,
    )?;
    let repo_algorithm = match algorithm {
        RecoveryHashAlgorithm::Md5 => DeletedRecoveryHashAlgorithm::Md5,
        RecoveryHashAlgorithm::Sha1 => DeletedRecoveryHashAlgorithm::Sha1,
        RecoveryHashAlgorithm::Sha256 => DeletedRecoveryHashAlgorithm::Sha256,
    };
    let matches = DeletedRecoveryRepo::new(&source.connection)
        .search_by_hash(
            &data_source_id.0,
            repo_algorithm,
            normalized_hash,
            HASH_SEARCH_LIMIT,
        )?
        .into_iter()
        .map(|(scan, recovery)| {
            mapping::recovery(
                recovery,
                &scan.data_source_id,
                scan.partition_index,
                &scan.filesystem_type,
                scan.filesystem_uuid.as_deref(),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(DeletedRecoveryHashSearch {
        algorithm,
        normalized_hash: normalized_hash.to_string(),
        matches,
    })
}
