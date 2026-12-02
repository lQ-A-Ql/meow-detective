use persistence_source::fjall::{encode_key, KeyPart, PersistMode, VersionedEnvelope};
use transport::CommandError;

pub(super) fn publish_projection_marker(
    source: &source_kernel::source_db::FjallReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<String, CommandError> {
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    let key = encode_key("projection", &[KeyPart::Text(source_id.into())])
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let receipt = source
        .write_envelope(
            persistence_source::fjall::KeyspaceName::Meta,
            key,
            &marker,
            PersistMode::SyncAll,
        )
        .map_err(|error| CommandError::internal(error.to_string()))?;
    Ok(hex::encode(receipt.batch_digest))
}

pub(super) fn ensure_projection_building(
    source: &source_kernel::source_db::FjallReadWriteSourceStorageHandle,
    source_id: &str,
    family: &str,
) -> Result<(), CommandError> {
    let building_kind = if family == "projection" {
        "source_projection_building"
    } else {
        "analysis_projection_building"
    };
    let key = encode_key(family, &[KeyPart::Text(source_id.to_owned())])
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let snapshot = source.snapshot();
    let current = source
        .read_envelope(
            &snapshot,
            persistence_source::fjall::KeyspaceName::Meta,
            &key,
        )
        .map_err(|error| CommandError::internal(error.to_string()))?;
    if current.is_some_and(|envelope| {
        envelope.record_kind == building_kind && envelope.source_id == source_id
    }) {
        return Ok(());
    }
    let marker = VersionedEnvelope::new(
        building_kind,
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    source
        .write_envelope(
            persistence_source::fjall::KeyspaceName::Meta,
            key,
            &marker,
            PersistMode::SyncAll,
        )
        .map_err(|error| CommandError::internal(error.to_string()))?;
    Ok(())
}

pub(super) fn catalog_projection_is_published(
    source: &source_kernel::source_db::FjallReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<bool, CommandError> {
    let snapshot = source.snapshot();
    let key = encode_key("projection", &[KeyPart::Text(source_id.to_owned())])
        .map_err(|error| CommandError::internal(error.to_string()))?;
    Ok(source
        .read_envelope(
            &snapshot,
            persistence_source::fjall::KeyspaceName::Meta,
            &key,
        )
        .map_err(|error| CommandError::internal(error.to_string()))?
        .is_some_and(|envelope| {
            (envelope.record_kind == "source_projection_complete"
                || envelope.record_kind == "catalog_projection_seeded")
                && envelope.source_id == source_id
        }))
}
