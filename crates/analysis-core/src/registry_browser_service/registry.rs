use super::{session::Session, RegistryBrowserError};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub(super) const TTL: Duration = Duration::from_secs(30 * 60);
pub(super) const MAX_HIVE_BYTES: usize = 128 * 1024 * 1024;
pub(super) const MAX_RETAINED_BYTES: usize = 256 * 1024 * 1024;
pub(super) const MAX_SESSIONS: usize = 8;
pub(super) const METADATA_BUDGET: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub struct RegistryBrowserRegistry {
    pub(super) state: Mutex<RegistryState>,
}
#[derive(Default)]
pub(super) struct RegistryState {
    pub sessions: HashMap<String, Session>,
    pub reads: u64,
    pub log_reads: u64,
    pub discovery_cursors: HashMap<String, DiscoveryCursor>,
}
pub(super) struct DiscoveryCursor {
    pub snapshot: Arc<DiscoverySnapshot>,
    pub start: usize,
}
pub(super) struct DiscoverySnapshot {
    pub case_id: String,
    pub source_id: String,
    pub scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    pub fingerprint: String,
    pub hives: Vec<domain::registry_browser::RegistryHiveDescriptor>,
    pub bytes: usize,
    pub created: Instant,
}
impl DiscoverySnapshot {
    pub fn new(
        scope: source_kernel::source_runtime::read_scope::SourceReadScope,
        fingerprint: String,
        hives: Vec<domain::registry_browser::RegistryHiveDescriptor>,
    ) -> Self {
        let case_id = scope.source().case_id.clone();
        let source_id = scope.source().source_id.clone();
        let bytes = std::mem::size_of::<Self>()
            + case_id.capacity()
            + source_id.capacity()
            + fingerprint.capacity()
            + hives.capacity()
                * std::mem::size_of::<domain::registry_browser::RegistryHiveDescriptor>()
            + hives
                .iter()
                .map(|hive| {
                    hive.file_id.capacity()
                        + hive.data_source_id.capacity()
                        + hive.name.capacity()
                        + hive.evidence_path.capacity()
                        + hive.profile_label.as_ref().map_or(0, String::capacity)
                        + scope.source().case_id.len()
                        + scope.source().source_id.len()
                        + scope.generation_identity().len()
                        + hive.file_ref.local_id().map_or(0, str::len)
                })
                .sum::<usize>();
        Self {
            case_id,
            source_id,
            scope,
            fingerprint,
            hives,
            bytes,
            created: Instant::now(),
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct RegistryBrowserStats {
    pub session_count: usize,
    pub retained_bytes: usize,
    pub hive_reads: u64,
    pub log_reads: u64,
}
impl RegistryBrowserRegistry {
    pub(super) fn lock(&self) -> Result<MutexGuard<'_, RegistryState>, RegistryBrowserError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| RegistryBrowserError::Internal)?;
        state.sessions.retain(|_, s| s.last_used.elapsed() < TTL);
        state
            .discovery_cursors
            .retain(|_, cursor| cursor.snapshot.created.elapsed() < TTL);
        Ok(state)
    }
    pub fn invalidate_case(&self, case_id: &str) -> Result<(), RegistryBrowserError> {
        let mut state = self.lock()?;
        state.sessions.retain(|_, s| s.source.case_id != case_id);
        state
            .discovery_cursors
            .retain(|_, c| c.snapshot.case_id != case_id);
        Ok(())
    }
    pub fn invalidate_source(
        &self,
        case_id: &str,
        source_id: &str,
    ) -> Result<(), RegistryBrowserError> {
        let mut state = self.lock()?;
        state
            .sessions
            .retain(|_, s| s.source.case_id != case_id || s.source.data_source_id != source_id);
        state
            .discovery_cursors
            .retain(|_, c| c.snapshot.case_id != case_id || c.snapshot.source_id != source_id);
        Ok(())
    }
    pub fn stats(&self) -> Result<RegistryBrowserStats, RegistryBrowserError> {
        let s = self.lock()?;
        Ok(RegistryBrowserStats {
            session_count: s.sessions.len(),
            retained_bytes: s.bytes(),
            hive_reads: s.reads,
            log_reads: s.log_reads,
        })
    }
}
impl RegistryState {
    pub fn bytes(&self) -> usize {
        let mut seen = HashSet::new();
        let discovery_bytes: usize = self
            .discovery_cursors
            .values()
            .filter(|cursor| seen.insert(Arc::as_ptr(&cursor.snapshot)))
            .map(|cursor| cursor.snapshot.bytes)
            .sum();
        self.sessions
            .values()
            .map(|s| s.hive.retained_bytes() + METADATA_BUDGET)
            .sum::<usize>()
            + discovery_bytes
    }
    pub fn reserve(&mut self, bytes: usize) -> Result<(), RegistryBrowserError> {
        // Opens and reads hold the mutex throughout. Evicted buffers have no
        // external leases, so the accounting includes all in-flight snapshots.
        while self.sessions.len() >= MAX_SESSIONS
            || self.bytes().saturating_add(bytes) > MAX_RETAINED_BYTES
        {
            let oldest = self
                .sessions
                .iter()
                .min_by_key(|(_, s)| s.last_used)
                .map(|(id, _)| id.clone())
                .ok_or(RegistryBrowserError::Busy)?;
            self.sessions.remove(&oldest);
        }
        Ok(())
    }
}
pub(super) fn touch(session: &mut Session) {
    session.last_used = Instant::now();
}
