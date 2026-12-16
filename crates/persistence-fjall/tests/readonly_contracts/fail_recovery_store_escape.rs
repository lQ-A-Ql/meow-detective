// error-code: E0599
pub fn escape(handle: &persistence_fjall::SourceReadHandle) {
    let _ = persistence_fjall::DeletedRecoveryRecordStore::from_read_handle(handle).source_store();
}
