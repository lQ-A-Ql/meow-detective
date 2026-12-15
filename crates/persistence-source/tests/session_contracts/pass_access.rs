pub fn read(session: &persistence_source::SourceReadSession) {
    let handle: persistence_source::store::SourceReadHandle = session.require_store().unwrap();
    let _ = handle.read_snapshot();
}
pub fn snapshot(session: &mut persistence_source::SourceReadSession) {
    let _ = session.with_read_snapshot(|snapshot| {
        snapshot.require_store().map(|handle| {
            let _ = handle.read_snapshot();
        })
    });
}
pub fn write(session: &mut persistence_source::SourceWriteSession) {
    let _ = session.with_immediate_tx(|tx| tx.bind_generation("source.fjall"));
}
