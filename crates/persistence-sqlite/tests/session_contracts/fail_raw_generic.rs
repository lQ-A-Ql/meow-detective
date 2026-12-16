// error-code: E0061
// error-message: argument
pub fn read<S: persistence_sqlite::CaseReadAccess + ?Sized>(session: &S) {
    let _ = session.raw_conn();
}
