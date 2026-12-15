// error-code: E0061
pub fn read(session: &dyn persistence_source::SourceReadAccess) {
    let _ = session.raw_conn();
}
