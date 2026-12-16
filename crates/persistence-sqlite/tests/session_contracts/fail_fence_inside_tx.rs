// error-code: E0499
// error-message: mutable
pub fn write(session: &mut persistence_sqlite::CaseWriteSession) {
    let transaction_owner = &mut *session;
    let _: persistence_sqlite::DbResult<()> = session.with_commit_fence(|| false, |_| Ok(()));
    let _ = transaction_owner.with_immediate_tx(|tx| tx.current_schema_version());
}
