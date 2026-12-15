//! Durability policy abstraction over the underlying source detail store.

/// Controls when source detail writes are flushed to durable storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteDurability {
    /// Buffer writes in memory until a later checkpoint or explicit sync.
    Buffered,
    /// Flush data pages to disk without a full metadata barrier.
    SyncData,
    /// Full durable sync barrier (`fsync`).
    SyncAll,
}

impl WriteDurability {
    pub(crate) fn into_persist_mode(self) -> persistence_fjall::PersistMode {
        match self {
            Self::Buffered => persistence_fjall::PersistMode::Buffer,
            Self::SyncData => persistence_fjall::PersistMode::SyncData,
            Self::SyncAll => persistence_fjall::PersistMode::SyncAll,
        }
    }
}

impl From<WriteDurability> for persistence_fjall::PersistMode {
    fn from(value: WriteDurability) -> Self {
        value.into_persist_mode()
    }
}

impl From<persistence_fjall::PersistMode> for WriteDurability {
    fn from(value: persistence_fjall::PersistMode) -> Self {
        match value {
            persistence_fjall::PersistMode::Buffer => Self::Buffered,
            persistence_fjall::PersistMode::SyncData => Self::SyncData,
            persistence_fjall::PersistMode::SyncAll => Self::SyncAll,
        }
    }
}
