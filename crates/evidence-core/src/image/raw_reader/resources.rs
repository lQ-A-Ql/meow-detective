use super::formats::Backend;
impl super::RawImageReader {
    /// Native mapping tables shared by reopened readers.
    pub fn metadata_bytes(&self) -> u64 {
        backend_bytes(&self.backend)
    }
}
fn backend_bytes(backend: &Backend) -> u64 {
    let (bytes, parent) = match backend {
        Backend::Flat { .. } => return 4096,
        Backend::DynamicVhd { bat, parent, .. } => (bat.len() * 4, parent),
        Backend::Qcow2 { l1, parent, .. } => (l1.len() * 8, parent),
        Backend::Vhdx { bat, parent, .. } => (bat.len() * 8, parent),
    };
    (bytes as u64)
        .saturating_add(4096)
        .saturating_add(parent.as_deref().map_or(0, backend_bytes))
}
