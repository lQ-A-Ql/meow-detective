use domain::FileEntryId;
use persistence_source::directory_queue::{DirectoryQueueEntry, DirectoryQueueSpill};

fn entry(parent: &str, path: &str, depth: u32) -> DirectoryQueueEntry {
    DirectoryQueueEntry {
        parent: FileEntryId(parent.into()),
        path: path.into(),
        depth,
    }
}

#[test]
fn spill_preserves_fifo_fields_and_deletes_popped_entries_across_refills() {
    let workspace = tempfile::tempdir().unwrap();
    let mut spill = DirectoryQueueSpill::new(workspace.path()).unwrap();
    assert!(spill.pop().unwrap().is_none());
    spill.push(entry("root", "", 0)).unwrap();
    spill
        .push(entry("parent-'\0", "/证据/child's\0name", u32::MAX))
        .unwrap();
    spill.push(entry("third", "/third", 3)).unwrap();

    assert_eq!(spill.pop().unwrap(), Some(entry("root", "", 0)));
    spill.push(entry("fourth", "/fourth", 4)).unwrap();
    assert_eq!(
        spill.pop().unwrap(),
        Some(entry("parent-'\0", "/证据/child's\0name", u32::MAX))
    );
    assert_eq!(spill.pop().unwrap(), Some(entry("third", "/third", 3)));
    assert_eq!(spill.pop().unwrap(), Some(entry("fourth", "/fourth", 4)));
    assert!(spill.pop().unwrap().is_none());
    assert!(spill.pop().unwrap().is_none());

    spill.push(entry("refilled", "/refilled", 1)).unwrap();
    assert_eq!(
        spill.pop().unwrap(),
        Some(entry("refilled", "/refilled", 1))
    );
    assert!(spill.pop().unwrap().is_none());
}

#[test]
fn spill_instances_in_one_workspace_remain_isolated() {
    let workspace = tempfile::tempdir().unwrap();
    let mut first = DirectoryQueueSpill::new(workspace.path()).unwrap();
    let mut second = DirectoryQueueSpill::new(workspace.path()).unwrap();
    first.push(entry("first", "/same/path", 1)).unwrap();
    second.push(entry("second", "/same/path", 2)).unwrap();

    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 2);
    assert_eq!(first.pop().unwrap(), Some(entry("first", "/same/path", 1)));
    assert!(first.pop().unwrap().is_none());
    assert_eq!(
        second.pop().unwrap(),
        Some(entry("second", "/same/path", 2))
    );
    assert!(second.pop().unwrap().is_none());
    drop(first);
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 1);
    drop(second);
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
}

#[test]
fn dropping_an_unconsumed_spill_cleans_up_its_temporary_file() {
    let workspace = tempfile::tempdir().unwrap();
    let mut spill = DirectoryQueueSpill::new(workspace.path()).unwrap();
    spill.push(entry("pending", "/pending", 1)).unwrap();
    let path = std::fs::read_dir(workspace.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(path
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("catalog-queue-"));
    assert!(path.is_file());

    drop(spill);

    assert!(!path.exists());
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
}

#[test]
fn missing_workspace_fails_without_creating_directories() {
    let workspace = tempfile::tempdir().unwrap();
    let missing = workspace.path().join("missing");

    assert!(DirectoryQueueSpill::new(&missing).is_err());
    assert!(!missing.exists());
    assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
}
