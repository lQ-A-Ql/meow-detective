use super::*;
use crate::{KeyspaceName, PersistMode};

#[test]
fn independent_sources_open_while_another_source_waits_for_its_path_owner() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    std::fs::create_dir(&first).unwrap();
    let first = first.canonicalize().unwrap();
    let opening = Arc::new(Mutex::new(()));
    SHARED_STORES
        .get_or_init(|| Mutex::new(SharedStores::default()))
        .lock()
        .unwrap()
        .opening
        .insert(first.clone(), Arc::downgrade(&opening));
    let guard = opening.lock().unwrap();
    let (ready, received) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let blocked =
            scope.spawn(|| open_shared_source_store(&first, DatabaseConfig::default()).unwrap());
        let independent = scope.spawn(|| {
            let store = open_shared_source_store(&second, DatabaseConfig::default()).unwrap();
            ready.send(store).unwrap();
        });
        let result = received.recv_timeout(std::time::Duration::from_secs(5));
        drop(guard);
        let first_store = blocked.join().unwrap();
        independent.join().unwrap();
        let second_store = result.expect("an unrelated source does not wait for the first path");
        assert_ne!(
            first_store.database().path(),
            second_store.database().path()
        );
        assert!(close_shared_source_stores_under(&first).unwrap().is_none());
    });
}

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
