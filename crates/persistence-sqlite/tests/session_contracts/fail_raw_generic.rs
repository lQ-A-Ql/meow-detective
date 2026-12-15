// error-code: E0061
pub fn read<S: persistence_sqlite::CaseReadAccess + ?Sized>(session: &S) {
    let _ = session.raw_conn();
}
