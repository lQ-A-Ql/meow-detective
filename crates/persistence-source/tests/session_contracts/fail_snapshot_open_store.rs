// error-code: E0624
pub fn read(snapshot: &persistence_source::SourceReadSnapshot<'_>) {
    let _ = snapshot.open_store().unwrap().unwrap().database();
}
