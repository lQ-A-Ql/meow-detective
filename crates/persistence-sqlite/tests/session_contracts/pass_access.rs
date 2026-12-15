pub fn read<S: persistence_sqlite::CaseReadAccess + ?Sized>(session: &S) {
    let _ = persistence_sqlite::notebook::steps_revision(session, "case");
    let _ = persistence_sqlite::notebook::list_steps(session, "case", &Default::default());
}
pub fn write(session: &mut persistence_sqlite::CaseWriteSession) {
    let _ = session.with_immediate_tx(|tx| tx.current_schema_version());
}
pub fn steps(session: &dyn persistence_sqlite::CaseReadAccess) {
    read(session);
}
