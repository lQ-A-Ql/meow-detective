use persistence_source::runtime::ReadWriteSourceStorageHandle;
use persistence_source::store::PersistMode;
use persistence_source::store::WriteBatchReceipt;
use persistence_source::test_fixtures::encode_key;
use persistence_source::test_fixtures::KeyPart;
use persistence_source::test_fixtures::KeyspaceName;
use persistence_source::test_fixtures::VersionedEnvelope;

pub fn mark_source_projection_complete(
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
) -> WriteBatchReceipt {
    let key = encode_key("projection", &[KeyPart::Text(source_id.to_owned())]).unwrap();
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    source
        .write_envelope(KeyspaceName::Meta, key, &marker, PersistMode::SyncAll)
        .unwrap()
}
