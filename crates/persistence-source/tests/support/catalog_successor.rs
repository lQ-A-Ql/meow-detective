use persistence_source::{control::generation, fjall, runtime};
use std::sync::atomic::AtomicBool;

pub fn publish(
    connection: &rusqlite::Connection,
    edit: impl FnOnce(&fjall::SourceStore),
) -> String {
    let source = persistence_source::control::identity::source_id(connection)
        .unwrap()
        .unwrap();
    let parent = generation::generation_name(connection).unwrap();
    let store = runtime::require_source_store(connection).unwrap();
    let attempt = uuid::Uuid::new_v4().to_string();
    let name = format!("source.fjall.build.{attempt}");
    let cancel = AtomicBool::new(false);
    let target = fjall::clone_catalog_generation_with_control(
        &store,
        &source,
        store.database().path().parent().unwrap().join(&name),
        Default::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    edit(&target);
    let receipt = target
        .write_envelope(
            fjall::KeyspaceName::Meta,
            fjall::encode_key("projection", &[fjall::KeyPart::Text(source.clone())]).unwrap(),
            &fjall::VersionedEnvelope::new(
                "source_projection_complete",
                1,
                format!("projection:{source}"),
                &source,
                1,
                source.as_bytes().to_vec(),
            ),
            fjall::PersistMode::SyncAll,
        )
        .unwrap();
    let digest = hex::encode(receipt.batch_digest);
    fjall::seal_source_generation_with_control(
        &target,
        &source,
        &attempt,
        &digest,
        &cancel,
        |_, _| {},
    )
    .unwrap();
    drop(target);
    generation::bind_generation_if_current(connection, &parent, &name).unwrap();
    digest
}

#[allow(dead_code)]
pub fn replace_file(connection: &rusqlite::Connection, entry: &domain::FileEntry) -> String {
    publish(connection, |target| {
        fjall::CatalogRecordStore::from_source_store(target.clone())
            .upsert(
                &persistence_source::repositories::file_repo::file_record(entry),
                fjall::PersistMode::SyncAll,
            )
            .unwrap();
    })
}
