// error-code: E0603
// error-message: sealed
pub fn construct() {
    let _ = persistence_sqlite::session::sealed::AccessKey;
}
