use super::*;

#[test]
fn directory_spill_preserves_every_queued_directory_and_releases_its_file() {
    let root = tempfile::tempdir().unwrap();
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
        assert_eq!(directory.path, format!("{index:04}/{}", "a".repeat(4096)));
        assert_eq!(directory.depth, 1);
    }
    assert!(queue.pop().unwrap().is_none());
    drop(queue);
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn memory_limit_spills_the_next_entry_and_keeps_later_pushes_in_fifo_order() {
    let root = tempfile::tempdir().unwrap();
    let mut queue = queue::DirectoryQueue::new(root.path());
    let parent = FileEntryId("memory-parent".into());
    let path = "a".repeat(4 * 1024 * 1024 - std::mem::size_of::<DirectoryWork>() - parent.0.len());
    queue
        .push(DirectoryWork {
            parent,
            path,
            depth: 0,
        })
        .unwrap();
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    queue
        .push(DirectoryWork {
            parent: FileEntryId("first-spill".into()),
            path: "/first-spill".into(),
            depth: 1,
        })
        .unwrap();
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    assert_eq!(queue.pop().unwrap().unwrap().parent.0, "memory-parent");
    queue
        .push(DirectoryWork {
            parent: FileEntryId("later-spill".into()),
            path: "/later-spill".into(),
            depth: 2,
        })
        .unwrap();

    assert_eq!(queue.pop().unwrap().unwrap().parent.0, "first-spill");
    assert_eq!(queue.pop().unwrap().unwrap().parent.0, "later-spill");
    assert!(queue.pop().unwrap().is_none());
    drop(queue);
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn dropping_a_queue_with_pending_spilled_directories_removes_the_spill() {
    let root = tempfile::tempdir().unwrap();
    let mut queue = queue::DirectoryQueue::new(root.path());
    queue
        .push(DirectoryWork {
            parent: FileEntryId("pending-parent".into()),
            path: "a".repeat(4 * 1024 * 1024),
            depth: 1,
        })
        .unwrap();
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);

    drop(queue);

    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}
