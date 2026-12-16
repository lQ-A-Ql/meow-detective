use domain::structure::{PhysicalContentBinding, SourceRevisionRef};
use persistence_fjall::{
    encode_key, KeyPart, KeyspaceName, PersistMode, SourceReadSnapshot, SourceStore,
    VersionedEnvelope,
};
use persistence_sqlite::{DbError, DbResult};
use sha2::{Digest, Sha256};

pub struct PhysicalContentRead {
    pub binding: PhysicalContentBinding,
    pub manifest: Vec<u8>,
    pub store: persistence_fjall::SourceReadHandle,
}

pub fn write_physical_content(
    access: &(impl crate::session::SourceWriteAccess + ?Sized),
    binding: &PhysicalContentBinding,
    manifest: &[u8],
) -> DbResult<()> {
    let conn = crate::session::write_conn(access);
    validate_owner(conn, &binding.source)?;
    if binding.backing_paths.is_empty()
        || binding.manifest_sha256 != hex::encode(Sha256::digest(manifest))
    {
        return Err(DbError::System(
            "physical content identity is invalid".into(),
        ));
    }
    let store = crate::runtime::open_store_for_write_raw(conn)?
        .ok_or_else(|| DbError::System("physical content generation is missing".into()))?;
    let snapshot = store.database().read_snapshot();
    for (family, payload) in [
        ("physical.content.manifest", manifest.to_vec()),
        (
            "physical.content.binding",
            serde_json::to_vec(binding).map_err(error)?,
        ),
    ] {
        let key = key(family, &binding.source)?;
        let envelope = VersionedEnvelope::new(
            family,
            1,
            binding.source.source_id.clone(),
            binding.source.source_id.clone(),
            binding.source.revision,
            payload,
        );
        if let Some(prior) = store
            .read_envelope(&snapshot, KeyspaceName::Meta, &key)
            .map_err(error)?
        {
            if prior.payload != envelope.payload || prior.revision != envelope.revision {
                return Err(DbError::System("physical content identity changed".into()));
            }
        } else {
            store
                .write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)
                .map_err(error)?;
        }
    }
    Ok(())
}

pub fn read_physical_content_binding(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
    source: &SourceRevisionRef,
) -> DbResult<PhysicalContentBinding> {
    let conn = crate::session::read_conn(access);
    validate_owner(conn, source)?;
    let store = crate::runtime::require_source_store_from_access_raw(access)?;
    read_binding(&store, &store.database().read_snapshot(), source)
}

fn read_binding(
    store: &SourceStore,
    snapshot: &SourceReadSnapshot,
    source: &SourceRevisionRef,
) -> DbResult<PhysicalContentBinding> {
    let binding: PhysicalContentBinding =
        serde_json::from_slice(&read(store, snapshot, source, "physical.content.binding")?)
            .map_err(error)?;
    if binding.source != *source || binding.backing_paths.is_empty() {
        return Err(DbError::System(
            "physical content binding differs from revision".into(),
        ));
    }
    Ok(binding)
}

pub fn read_physical_content(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
    source: &SourceRevisionRef,
) -> DbResult<PhysicalContentRead> {
    let conn = crate::session::read_conn(access);
    validate_owner(conn, source)?;
    let store = crate::runtime::require_source_store_from_access_raw(access)?;
    let snapshot = store.database().read_snapshot();
    let binding = read_binding(&store, &snapshot, source)?;
    let manifest = read(&store, &snapshot, source, "physical.content.manifest")?;
    if binding.manifest_sha256 != hex::encode(Sha256::digest(&manifest)) {
        return Err(DbError::System(
            "physical content manifest digest changed".into(),
        ));
    }
    Ok(PhysicalContentRead {
        binding,
        manifest,
        store: store.database().read_handle(),
    })
}

fn read(
    store: &SourceStore,
    snapshot: &SourceReadSnapshot,
    source: &SourceRevisionRef,
    family: &str,
) -> DbResult<Vec<u8>> {
    let envelope = store
        .read_envelope(snapshot, KeyspaceName::Meta, &key(family, source)?)
        .map_err(error)?
        .ok_or_else(|| DbError::System("physical content identity is missing".into()))?;
    if envelope.record_kind != family
        || envelope.source_id != source.source_id
        || envelope.revision != source.revision
    {
        return Err(DbError::System(
            "physical content record identity differs".into(),
        ));
    }
    Ok(envelope.payload)
}

fn validate_owner(conn: &rusqlite::Connection, source: &SourceRevisionRef) -> DbResult<()> {
    if crate::control::identity::source_id_raw(conn)?.as_deref() != Some(source.source_id.as_str())
    {
        return Err(DbError::System("physical content owner differs".into()));
    }
    Ok(())
}

fn key(family: &str, source: &SourceRevisionRef) -> DbResult<Vec<u8>> {
    encode_key(
        family,
        &[
            KeyPart::Text(source.source_id.clone()),
            KeyPart::U64(source.revision),
        ],
    )
    .map_err(error)
}

fn error(error: impl std::fmt::Display) -> DbError {
    DbError::System(error.to_string())
}

#[cfg(test)]
#[path = "../../tests/unit/physical_content_owner.rs"]
mod tests;
