// error-code: E0599
pub fn read(snapshot: &persistence_source::SourceReadSnapshot<'_>) {
    let _ = snapshot.require_store().unwrap().database();
    let _ = snapshot.open_store().unwrap().unwrap().database();
}
