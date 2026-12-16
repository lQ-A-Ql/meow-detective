use persistence_source::store::PersistMode;
use persistence_source::SourceReadAccess;
use serde_json::Value;

use crate::import_pipeline::error::CatalogBuildError;
use persistence_source::runtime::ReadWriteSourceStorageHandle;

const BATCH_SIZE: usize = 512;

pub(super) fn mirror_namespace_locators(
    connection: &(impl SourceReadAccess + ?Sized),
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
    cancel: &std::sync::atomic::AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), CatalogBuildError> {
    let payloads =
        persistence_source::repositories::cephfs_projection_ops::namespace_locator_payloads(
            connection,
            source_id,
            cancel,
            deadline_unix_ms,
        )?;
    let mut batch = Vec::with_capacity(BATCH_SIZE);
    for (entry_id, payload) in payloads {
        super::generation::check_active(cancel, deadline_unix_ms)?;
        let payload = Value::Object(payload);
        batch.push(persistence_source::store::ParserRecord {
            id: format!("namespace-locator:{entry_id}"),
            data_source_id: source_id.to_owned(),
            family: "cephfs".to_owned(),
            kind: "ceph_fs_namespace_locator".to_owned(),
            status: "ready".to_owned(),
            summary_sha256: infrastructure::hashing::sha256_bytes(payload.to_string().as_bytes()),
            payload,
        });
        if batch.len() == BATCH_SIZE {
            source.parser_upsert_batch(&batch, PersistMode::Buffer)?;
            batch.clear();
        }
    }
    if !batch.is_empty() {
        source.parser_upsert_batch(&batch, PersistMode::Buffer)?;
    }
    Ok(())
}
