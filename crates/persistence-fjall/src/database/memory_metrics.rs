use super::SourceDatabase;
use crate::KeyspaceName;
use fjall::AbstractTree;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyspaceMemoryMetrics {
    pub keyspace: KeyspaceName,
    pub active_memtable_bytes: u64,
    pub sealed_memtables: usize,
    pub retained_versions: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseMemoryMetrics {
    /// Engine accounting for current active and queued memtables.
    pub write_buffer_bytes: u64,
    /// Current block cache usage. Default databases share this value process-wide.
    pub block_cache_bytes: u64,
    /// Configured capacity of the shared default or explicit private block cache.
    pub block_cache_capacity_bytes: u64,
    pub outstanding_flushes: usize,
    pub active_compactions: usize,
    pub keyspaces: Vec<KeyspaceMemoryMetrics>,
}

impl SourceDatabase {
    pub fn memory_metrics(&self) -> DatabaseMemoryMetrics {
        let engine = self.inner.engine.inner();
        let mut keyspaces = self
            .inner
            .keyspaces
            .iter()
            .map(|(name, keyspace)| {
                let tree = &keyspace.tree;
                KeyspaceMemoryMetrics {
                    keyspace: *name,
                    active_memtable_bytes: tree.active_memtable().size(),
                    sealed_memtables: tree.sealed_memtable_count(),
                    retained_versions: tree.get_version_history_lock().len(),
                }
            })
            .collect::<Vec<_>>();
        keyspaces.sort_unstable_by_key(|metrics| metrics.keyspace.as_str());
        DatabaseMemoryMetrics {
            write_buffer_bytes: engine.write_buffer_size(),
            block_cache_bytes: engine.cache_size(),
            block_cache_capacity_bytes: engine.cache_capacity(),
            outstanding_flushes: engine.outstanding_flushes(),
            active_compactions: engine.active_compactions(),
            keyspaces,
        }
    }
}
