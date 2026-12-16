use crate::{
    KeyspaceName, Result, SourceReadHandle, SourceReadSnapshot, SourceStore, VersionedEnvelope,
};

mod sealed {
    pub trait Sealed {}
    impl Sealed for crate::SourceStore {}
    impl Sealed for crate::SourceReadHandle {}
}

/// The sealed read operations shared by writer and reader record stores.
pub trait SourceRecordRead: sealed::Sealed {
    fn record_snapshot(&self) -> SourceReadSnapshot;
    fn read_envelope(
        &self,
        snapshot: &SourceReadSnapshot,
        keyspace: KeyspaceName,
        key: &[u8],
    ) -> Result<Option<VersionedEnvelope>>;
}

impl SourceRecordRead for SourceStore {
    fn record_snapshot(&self) -> SourceReadSnapshot {
        self.database().read_snapshot()
    }

    fn read_envelope(
        &self,
        snapshot: &SourceReadSnapshot,
        keyspace: KeyspaceName,
        key: &[u8],
    ) -> Result<Option<VersionedEnvelope>> {
        SourceStore::read_envelope(self, snapshot, keyspace, key)
    }
}

impl SourceRecordRead for SourceReadHandle {
    fn record_snapshot(&self) -> SourceReadSnapshot {
        self.read_snapshot()
    }

    fn read_envelope(
        &self,
        snapshot: &SourceReadSnapshot,
        keyspace: KeyspaceName,
        key: &[u8],
    ) -> Result<Option<VersionedEnvelope>> {
        SourceReadHandle::read_envelope(self, snapshot, keyspace, key)
    }
}
