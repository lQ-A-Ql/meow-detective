// error-code: E0599
pub fn mutate(handle: &persistence_fjall::SourceReadHandle) {
    use persistence_fjall::*;
    let _ =
        PartitionRecordStore::from_read_handle(handle).delete("source", "id", PersistMode::SyncAll);
}
