use super::*;

#[test]
fn directory_spill_preserves_every_queued_directory_and_releases_its_file() {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/queue-tests");
    std::fs::create_dir_all(&directory).unwrap();
    let root = tempfile::tempdir_in(directory).unwrap();
    let mut queue = queue::DirectoryQueue::new(root.path());
    for index in 0..2000 {
        queue
            .push(DirectoryWork {
                parent: FileEntryId(index.to_string()),
                path: format!("{index:04}/{}", "a".repeat(4096)),
                depth: 1,
            })
            .unwrap();
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    for index in 0..2000 {
        let directory = queue.pop().unwrap().unwrap();
        assert_eq!(directory.parent.0, index.to_string());
    }
    assert!(queue.pop().unwrap().is_none());
    drop(queue);
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}
