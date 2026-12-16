// error-code: E0277
// error-message: ReadConn
pub struct Foreign;
impl persistence_sqlite::CaseReadAccess for Foreign {
    type Mode = persistence_sqlite::ReadOnly;
}
