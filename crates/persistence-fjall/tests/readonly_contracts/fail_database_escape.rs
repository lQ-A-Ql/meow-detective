// error-code: E0624
pub fn escape(handle: &persistence_fjall::SourceReadHandle) {
    let _ = handle.database();
}
