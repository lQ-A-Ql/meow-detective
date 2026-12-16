// error-code: E0624
pub fn read(snapshot: &persistence_source::SourceReadSnapshot<'_>) {
    let _ = snapshot.require_store().unwrap().database();
}
