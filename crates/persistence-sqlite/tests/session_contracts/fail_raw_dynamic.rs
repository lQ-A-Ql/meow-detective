// error-code: E0061
pub fn read(session: &dyn persistence_sqlite::CaseReadAccess) {
    let _ = session.raw_conn();
}
