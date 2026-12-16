// error-code: E0277
pub fn escalate(handle: persistence_fjall::SourceReadHandle) -> persistence_fjall::SourceStore {
    handle.into()
}
