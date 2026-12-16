// error-code: E0308
// error-message: mismatched types
pub fn read<S: persistence_sqlite::CaseReadAccess + ?Sized>(session: &S) {
    let _ = session.raw_conn(());
}
