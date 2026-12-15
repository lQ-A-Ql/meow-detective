// error-code: E0277
pub fn write(session: &persistence_sqlite::CaseReadSession) {
    fn require_write(_: &impl persistence_sqlite::CaseWriteAccess) {}
    require_write(session);
}
