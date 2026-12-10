use super::*;
use crate::{KeyspaceName, PersistMode};

#[test]
fn shared_close_signal_completes_after_the_final_snapshot_releases_the_engine() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/shared-source-lifecycle");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let path = directory.path().join("source.fjall");
    let store = open_shared_source_store(&path, DatabaseConfig::default()).unwrap();
    store
        .write_raw(
            KeyspaceName::Meta,
            b"identity".to_vec(),
            b"retained-record".to_vec(),
            PersistMode::SyncAll,
        )
        .unwrap();
    let registered = SharedStore::new(&store);
    let snapshot = store.database().read_snapshot();
    assert!(!registered.close.is_completed());
    drop(store);
    assert!(registered.upgrade().unwrap().is_some());
    assert!(!registered.close.is_completed());
    assert_eq!(
        snapshot.get(KeyspaceName::Meta, b"identity").unwrap(),
        Some(b"retained-record".to_vec())
    );
    drop(snapshot);
    registered.close.wait().unwrap();
    assert!(registered.close.is_completed());
    assert!(registered.upgrade().unwrap().is_none());
    let reopened = SourceDatabase::open(&path, DatabaseConfig::default()).unwrap();
    assert_eq!(
        reopened
            .read_snapshot()
            .get(KeyspaceName::Meta, b"identity")
            .unwrap(),
        Some(b"retained-record".to_vec())
    );
}
