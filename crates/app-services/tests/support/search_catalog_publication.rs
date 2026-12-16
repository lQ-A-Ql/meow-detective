use domain::FileEntry;
use persistence_source::control::bind_generation_if_current;
use persistence_source::control::generation_name;
use persistence_source::repositories::file_record;
use persistence_source::runtime::open_store_for_write;
use persistence_source::store::seal_source_generation_with_control;
use persistence_source::store::CatalogRecordStore;
use persistence_source::store::PersistMode;
use persistence_source::test_fixtures::clone_catalog_generation_with_control;
use persistence_source::test_fixtures::SOURCE_GENERATION_MANIFEST_FILE;
use std::sync::atomic::AtomicBool;

pub fn publish(
    connection: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source_id: &str,
    entries: &[FileEntry],
) {
    let original = open_store_for_write(connection).unwrap().unwrap();
    let previous = generation_name(connection).unwrap();
    let name = format!("source.fjall.build.search-{}", uuid::Uuid::new_v4());
    let sealed = original
        .database()
        .path()
        .join(SOURCE_GENERATION_MANIFEST_FILE)
        .try_exists()
        .unwrap();
    let cancel = AtomicBool::new(false);
    let target = if sealed {
        clone_catalog_generation_with_control(
            &original,
            source_id,
            original.database().path().with_file_name(&name),
            Default::default(),
            &cancel,
            |_| {},
        )
        .unwrap()
    } else {
        (*original).clone()
    };
    let catalog = CatalogRecordStore::from_source_store(target.clone());
    let records = entries.iter().map(file_record).collect::<Vec<_>>();
    catalog
        .upsert_batch(&records, PersistMode::SyncAll)
        .unwrap();
    seal_source_generation_with_control(
        &target,
        source_id,
        "search-test",
        &domain::structure::canonical_identity_digest("search-catalog-input-v1", &records).unwrap(),
        &cancel,
        |_, _| {},
    )
    .unwrap();
    if sealed {
        bind_generation_if_current(connection, &previous, &name).unwrap();
    }
}
