use evidence_access::{datasource_service, file_service};
use evidence_core::FileSystemReader;
use std::{collections::HashMap, sync::atomic::AtomicBool};

pub struct PartitionEnumerationRequest<'a> {
    pub conn: &'a rusqlite::Connection,
    pub data_source_id: &'a domain::DataSourceId,
    pub fs: &'a dyn FileSystemReader,
    pub root_name: &'a str,
    pub placeholder_roots: &'a HashMap<usize, domain::FileEntryId>,
    pub candidate: &'a datasource_service::ImageFilesystemCandidate,
    pub progress_cb: Option<&'a dyn Fn(u32)>,
    pub cancel_token: Option<&'a AtomicBool>,
    pub deadline_unix_ms: Option<u64>,
}

pub fn enumerate_partition_with_fs(
    request: PartitionEnumerationRequest<'_>,
) -> persistence_sqlite::DbResult<file_service::EnumerationStats> {
    let index = request.candidate.partition_index.ok_or_else(|| {
        persistence_sqlite::DbError::System("Filesystem partition identity is missing".into())
    })?;
    let root = match request.placeholder_roots.get(&index) {
        Some(root) => root.clone(),
        None => file_service::insert_partition_placeholder_root(
            request.conn,
            request.data_source_id,
            index,
            request.root_name,
            "queued",
        )?,
    };
    file_service::replace_placeholder_root_with_real_and_cancel(
        request.conn,
        &root,
        request.fs,
        Some(request.root_name),
        request.progress_cb,
        request.cancel_token,
        request.deadline_unix_ms,
    )
}
