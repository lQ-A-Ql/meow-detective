// error-code: E0599
pub fn read(snapshot: &persistence_source::SourceReadSnapshot<'_>) {
    let _ = snapshot.open_store().unwrap().unwrap().write_raw(
        persistence_source::store::test_fixtures::KeyspaceName::Meta,
        b"contract".to_vec(),
        b"forbidden".to_vec(),
        persistence_source::store::PersistMode::SyncAll,
    );
}
