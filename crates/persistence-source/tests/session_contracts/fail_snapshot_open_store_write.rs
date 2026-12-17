// error-code: E0599
pub fn read(snapshot: &persistence_source::SourceReadSnapshot<'_>) {
    let _ = snapshot.open_store().unwrap().unwrap().write_raw();
}
