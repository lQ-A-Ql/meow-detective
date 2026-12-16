// error-code: E0599
pub fn mutate(handle: &persistence_fjall::SourceReadHandle) {
    use persistence_fjall::*;
    let _ = DeletedRecoveryRecordStore::from_read_handle(handle).delete_scan(
        "source",
        "id",
        PersistMode::SyncAll,
    );
}
