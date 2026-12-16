// error-code: E0624
pub fn read(session: &persistence_source::SourceReadSession) {
    let _ = session.open_store().unwrap().unwrap().database();
}
