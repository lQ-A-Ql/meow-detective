// error-code: E0599
pub fn read(session: &persistence_source::SourceReadSession) {
    let _ = session.require_store().unwrap().database();
    let _ = session.open_store().unwrap().unwrap().database();
}
