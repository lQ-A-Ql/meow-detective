use persistence_sqlite::test_fixtures::SearchIdSorter;
use sha2::{Digest, Sha256};

#[test]
fn search_ids_are_unique_and_hashed_in_binary_order() {
    let directory = tempfile::tempdir().unwrap();
    let sorter = SearchIdSorter::open(&directory.path().join("search.db")).unwrap();
    for id in ["b", "a", "A"] {
        sorter.insert(id).unwrap();
    }
    assert!(sorter.insert("a").is_err());
    assert_eq!(
        sorter.finish().unwrap(),
        hex::encode(Sha256::digest(b"A\na\nb\n"))
    );
}
