use persistence_source::{
    control::generation,
    runtime,
    store::{self, test_fixtures},
};
use std::sync::atomic::AtomicBool;

pub fn publish(
    connection: &(impl persistence_source::SourceWriteAccess + ?Sized),
    edit: impl FnOnce(&store::SourceStore),
) -> String {
    let source = persistence_source::control::identity::source_id(connection)
        .unwrap()
        .unwrap();
    let parent = generation::generation_name(connection).unwrap();
    let store = runtime::open_store_for_write(connection).unwrap().unwrap();
    let attempt = uuid::Uuid::new_v4().to_string();
    let name = format!("source.fjall.build.{attempt}");
    let cancel = AtomicBool::new(false);
    let target = test_fixtures::clone_catalog_generation_with_control(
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
            test_fixtures::KeyspaceName::Meta,
            test_fixtures::encode_key(
                "projection",
                &[test_fixtures::KeyPart::Text(source.clone())],
            )
            .unwrap(),
            &test_fixtures::VersionedEnvelope::new(
                "source_projection_complete",
                1,
                format!("projection:{source}"),
                &source,
                1,
                source.as_bytes().to_vec(),
            ),
            store::PersistMode::SyncAll,
        )
        .unwrap();
    let digest = hex::encode(receipt.batch_digest);
    store::seal_source_generation_with_control(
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
pub fn replace_file(
    connection: &(impl persistence_source::SourceWriteAccess + ?Sized),
    entry: &domain::FileEntry,
) -> String {
    publish(connection, |target| {
        store::CatalogRecordStore::from_source_store(target.clone())
            .upsert(
                &persistence_source::repositories::file_repo::file_record(entry),
                store::PersistMode::SyncAll,
            )
            .unwrap();
    })
}
