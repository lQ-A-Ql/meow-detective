use super::*;
use std::sync::mpsc;
use std::time::Duration;

struct RecordingEvictor {
    evicted: Mutex<Vec<PathBuf>>,
}

impl SearchIndexReaderEvictor for RecordingEvictor {
    fn evict_index_dir(&self, index_dir: &Path) {
        self.evicted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(index_dir.to_path_buf());
    }
}

#[test]
fn quiesce_waits_for_active_readers_evicts_cache_and_blocks_new_readers() {
    let temp = tempfile::tempdir().unwrap();
    let index_dir = temp.path().join("sources").join("src-1").join("index");
    std::fs::create_dir_all(&index_dir).unwrap();
    let canonical = std::fs::canonicalize(&index_dir).unwrap();

    let evictor = Arc::new(RecordingEvictor {
        evicted: Mutex::new(Vec::new()),
    });
    register_search_index_evictor(evictor.clone());

    let reader = acquire_search_index_read(&index_dir).unwrap();
    let (writer_entered_tx, writer_entered_rx) = mpsc::channel();
    let (release_writer_tx, release_writer_rx) = mpsc::channel();
    let writer_dir = index_dir.clone();
    let writer_handle = std::thread::spawn(move || {
        let _guard = quiesce_search_index_dir(&writer_dir).unwrap();
        writer_entered_tx.send(()).unwrap();
        release_writer_rx.recv().unwrap();
    });

    assert!(
        writer_entered_rx
            .recv_timeout(Duration::from_millis(100))
            .is_err(),
        "writer must wait for the active reader guard to drop"
    );

    drop(reader);
    writer_entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("writer should acquire gate after active reader drops");
    {
        let evicted = evictor.evicted.lock().unwrap();
        assert!(
            evicted.iter().any(|path| path == &canonical),
            "expected evictor to receive canonical index dir {canonical:?}, got {evicted:?}"
        );
    }

    let (second_reader_tx, second_reader_rx) = mpsc::channel();
    let reader_dir = index_dir.clone();
    let reader_handle = std::thread::spawn(move || {
        let _guard = acquire_search_index_read(&reader_dir).unwrap();
        second_reader_tx.send(()).unwrap();
    });
    assert!(
        second_reader_rx
            .recv_timeout(Duration::from_millis(100))
            .is_err(),
        "new readers must block while writer holds the gate"
    );

    release_writer_tx.send(()).unwrap();
    writer_handle.join().unwrap();
    second_reader_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("waiting reader should proceed once writer drops gate");
    reader_handle.join().unwrap();
}

#[test]
fn eviction_panic_releases_the_gate_held_by_waiters() {
    struct FailingEviction(PathBuf);

    impl SearchIndexReaderEvictor for FailingEviction {
        fn evict_index_dir(&self, index_dir: &Path) {
            assert_ne!(index_dir, self.0, "index eviction panicked");
        }
    }

    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let slot = gate_slot(&path);
    let eviction = Arc::new(FailingEviction(path.clone()));
    register_search_index_evictor(eviction.clone());
    let result = std::panic::catch_unwind(|| quiesce_search_index_dir(&path));
    assert!(result.is_err());
    drop(eviction);
    assert!(!slot.state.lock().unwrap().writer_active);
    drop(acquire_search_index_read(&path).unwrap());
    drop(quiesce_search_index_dir(&path).unwrap());
}

#[test]
fn same_search_index_dir_matches_canonical_and_uncreated_paths() {
    let temp = tempfile::tempdir().unwrap();
    let existing = temp.path().join("sources");
    std::fs::create_dir_all(&existing).unwrap();
    let missing_child = existing.join("src-2").join("index");
    let dot_segment = temp
        .path()
        .join(".")
        .join("sources")
        .join("src-2")
        .join("index");
    assert!(same_search_index_dir(&missing_child, &dot_segment));
    #[cfg(windows)]
    {
        let upper = PathBuf::from(missing_child.to_string_lossy().to_uppercase());
        assert!(same_search_index_dir(&missing_child, &upper));
    }
}
