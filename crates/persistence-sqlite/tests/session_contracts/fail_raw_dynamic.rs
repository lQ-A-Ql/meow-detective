// error-code: E0061
// error-message: argument
pub fn read(session: &dyn persistence_sqlite::CaseReadAccess<Mode = persistence_sqlite::ReadOnly>) {
    let _ = session.raw_conn();
}
