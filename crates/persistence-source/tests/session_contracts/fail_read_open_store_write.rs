// error-code: E0599
pub fn read(session: &persistence_source::SourceReadSession) {
    let _ = session.open_store().unwrap().unwrap().write_raw(
        persistence_source::store::test_fixtures::KeyspaceName::Meta,
        b"contract".to_vec(),
        b"forbidden".to_vec(),
        persistence_source::store::PersistMode::SyncAll,
    );
}
