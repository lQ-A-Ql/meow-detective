use super::lock_writer;

#[test]
fn writer_excludes_reopening_the_same_case_and_releases_on_drop() {
    let first = testing::fixtures::workspace();
    let second = testing::fixtures::workspace();
    let owner = lock_writer(first.path()).unwrap();
    let other = lock_writer(second.path()).unwrap();
    assert_eq!(other.root(), second.path());
    let alias = first.path().join(".");
    let conflict = lock_writer(&alias)
        .err()
        .expect("case already has a writer");
    assert_eq!(conflict.kind(), std::io::ErrorKind::WouldBlock);
    drop(owner);
    assert!(lock_writer(&alias).is_ok());
}
