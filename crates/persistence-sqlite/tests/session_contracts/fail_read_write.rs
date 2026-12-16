// error-code: E0277
// error-message: CaseWriteAccess
pub fn write(session: &persistence_sqlite::CaseReadSession) {
    fn require_write(_: &impl persistence_sqlite::CaseWriteAccess) {}
    require_write(session);
}
