use super::LvmPublications;

#[test]
fn duplicate_lvm_publication_defers_without_blocking_other_volumes() {
    let publications = LvmPublications::default();
    let first = publications
        .try_admit_source("first".into())
        .unwrap()
        .unwrap();
    let other = publications
        .try_admit_source("other".into())
        .unwrap()
        .unwrap();
    for _ in 0..32 {
        assert!(publications
            .try_admit_source("first".into())
            .unwrap()
            .is_none());
    }
    // A slot is owned by the worker, not borrowed from its coordinator.
    std::thread::spawn(move || drop(first)).join().unwrap();
    assert!(publications
        .try_admit_source("first".into())
        .unwrap()
        .is_some());
    assert!(publications
        .try_admit_source("other".into())
        .unwrap()
        .is_none());
    drop(other);
    assert!(publications
        .try_admit_source("other".into())
        .unwrap()
        .is_some());
}
