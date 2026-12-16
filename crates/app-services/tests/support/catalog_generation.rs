use persistence_source::store::PersistMode;
use persistence_source::store::SourceStore;
use persistence_source::test_fixtures::DatabaseConfig;
use persistence_source::test_fixtures::ScanBounds;
use persistence_source::test_fixtures::WriteAction;

pub fn prepare_update(connection: &(impl persistence_source::SourceWriteAccess + ?Sized)) {
    let current = persistence_source::runtime::require_source_store_for_write(connection).unwrap();
    let generation = format!("source.fjall.build.{}", uuid::Uuid::new_v4());
    let next = SourceStore::open(
        current
            .database()
            .path()
            .parent()
            .unwrap()
            .join(&generation),
        DatabaseConfig::default(),
    )
    .unwrap();
    let snapshot = current.database().read_snapshot();
    for keyspace in current.database().keyspace_names() {
        let mut cursor = None;
        loop {
            let page = snapshot
                .range_keyset(keyspace, ScanBounds::unbounded(), cursor.as_deref(), 4096)
                .unwrap();
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(|entry| entry.key.clone());
            let actions = page
                .into_iter()
                .map(|entry| WriteAction::Put {
                    keyspace,
                    key: entry.key,
                    value: entry.value,
                })
                .collect::<Vec<_>>();
            next.database()
                .write_batch(&actions, PersistMode::SyncAll)
                .unwrap();
        }
    }
    persistence_source::control::bind_generation(connection, &generation).unwrap();
}
