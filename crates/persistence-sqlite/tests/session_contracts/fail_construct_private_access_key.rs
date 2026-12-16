// error-code: E0603
// error-message: session
pub fn construct() {
    let _ = persistence_sqlite::session::sealed::AccessKey;
}
