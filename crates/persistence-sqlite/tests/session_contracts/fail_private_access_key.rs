// error-code: E0603
// error-message: session
use persistence_sqlite::session::sealed::AccessKey;

pub fn construct() {
    let _ = AccessKey;
}
