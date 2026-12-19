use domain::{DataSourceId, FileEntry, FileEntryId};
use evidence_core::FsNode;
use persistence_source::{repositories::file_record, store::FileEntryRecord};
use persistence_sqlite::DbResult;
pub(crate) use source_kernel::resources::MemoryCharge as BatchReservation;
use source_kernel::resources::{ResourceError, ResourcePool};

const TARGET_BYTES: usize = 1024 * 1024;

pub struct CatalogBatch {
    entries: Vec<FileEntry>,
    reservation: BatchReservation,
}

impl CatalogBatch {
    pub(super) fn new() -> Self {
        Self {
            entries: Vec::new(),
            reservation: BatchReservation::default(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &FileEntry> {
        self.entries.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut FileEntry> {
        self.entries.iter_mut()
    }

    pub(super) fn admit(
        &mut self,
        pool: &ResourcePool,
        node: &FsNode,
        source: &DataSourceId,
        parent: &FileEntryId,
    ) -> DbResult<bool> {
        let cap = self.entries.capacity();
        let slots = if self.entries.len() == cap {
            cap.saturating_mul(2).max(1)
        } else {
            cap
        };
        // Include FileEntry, the temporary FileEntryRecord projection, and
        // their owned strings. The storage engine has a separate lifetime.
        let strings = node
            .path
            .len()
            .saturating_add(node.name.len().saturating_mul(2))
            .saturating_add(source.0.len())
            .saturating_add(parent.0.len())
            .saturating_add(36);
        let additional = (slots - cap)
            .saturating_mul(
                std::mem::size_of::<FileEntry>() + std::mem::size_of::<FileEntryRecord>(),
            )
            .saturating_add(strings.saturating_mul(2));
        if !self.is_empty() && self.reservation.used().saturating_add(additional) > TARGET_BYTES {
            return Ok(false);
        }
        match self.reservation.grow(pool, additional) {
            Ok(()) => {
                if slots > cap {
                    self.entries
                        .try_reserve_exact(slots - self.entries.len())
                        .map_err(std::io::Error::other)?;
                }
                Ok(true)
            }
            Err(ResourceError::Busy | ResourceError::Limit { .. }) if !self.is_empty() => Ok(false),
            Err(error) => Err(error.into_io().into()),
        }
    }

    pub(super) fn push(&mut self, entry: FileEntry) {
        self.entries.push(entry);
    }

    pub(crate) fn project(self) -> ProjectedBatch {
        ProjectedBatch {
            records: self.entries.iter().map(file_record).collect(),
            _batch: self,
        }
    }
}

pub(crate) struct ProjectedBatch {
    records: Vec<FileEntryRecord>,
    _batch: CatalogBatch,
}

impl AsMut<[FileEntryRecord]> for ProjectedBatch {
    fn as_mut(&mut self) -> &mut [FileEntryRecord] {
        &mut self.records
    }
}

// The lease outlives all entries still held by the iterator. A consumer that
// retains moved entries past the batch must account for its own buffer.
impl IntoIterator for CatalogBatch {
    type Item = FileEntry;
    type IntoIter = CatalogBatchIter;

    fn into_iter(self) -> Self::IntoIter {
        CatalogBatchIter {
            entries: self.entries.into_iter(),
            _reservation: self.reservation,
        }
    }
}

pub struct CatalogBatchIter {
    entries: std::vec::IntoIter<FileEntry>,
    _reservation: BatchReservation,
}

impl Iterator for CatalogBatchIter {
    type Item = FileEntry;

    fn next(&mut self) -> Option<Self::Item> {
        self.entries.next()
    }
}
