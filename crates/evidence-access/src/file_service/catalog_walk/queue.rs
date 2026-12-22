use super::DirectoryWork;
use persistence_source::staging::DirectoryQueueEntry;
use persistence_source::staging::DirectoryQueueSpill;
use persistence_sqlite::DbResult;
use source_kernel::resources::{ResourceError, ResourcePermit, ResourcePool, Resources};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

const MEMORY_BYTES: usize = 4 * 1024 * 1024;

pub(super) struct DirectoryQueue {
    memory: VecDeque<DirectoryWork>,
    strings_bytes: usize,
    memory_permit: Option<ResourcePermit>,
    pool: ResourcePool,
    spill: Option<DirectoryQueueSpill>,
    workspace: PathBuf,
}

impl DirectoryQueue {
    pub(super) fn new(workspace: &Path, pool: ResourcePool) -> Self {
        Self {
            memory: VecDeque::new(),
            strings_bytes: 0,
            memory_permit: None,
            pool,
            spill: None,
            workspace: workspace.into(),
        }
    }

    pub(super) fn push(&mut self, work: DirectoryWork) -> DbResult<()> {
        let strings = string_bytes(&work);
        if self.spill.is_none() && self.try_memory_slot(strings)? {
            self.strings_bytes += strings;
            self.memory.push_back(work);
            return Ok(());
        }
        if self.spill.is_none() {
            self.spill = Some(DirectoryQueueSpill::new(&self.workspace)?);
            self.release_drained_memory();
        }
        self.spill
            .as_mut()
            .expect("queue database initialized")
            .push(DirectoryQueueEntry {
                parent: work.parent,
                path: work.path,
                depth: work.depth,
            })
    }

    pub(super) fn pop(&mut self) -> DbResult<Option<DirectoryWork>> {
        if let Some(work) = self.memory.pop_front() {
            self.strings_bytes -= string_bytes(&work);
            self.release_drained_memory();
            return Ok(Some(work));
        }
        let Some(spill) = &mut self.spill else {
            return Ok(None);
        };
        Ok(spill.pop()?.map(|entry| DirectoryWork {
            parent: entry.parent,
            path: entry.path,
            depth: entry.depth,
        }))
    }

    fn try_memory_slot(&mut self, strings: usize) -> DbResult<bool> {
        let capacity = self.memory.capacity();
        let target = if self.memory.len() == capacity {
            capacity.saturating_mul(2).max(1)
        } else {
            capacity
        };
        let required = target
            .saturating_mul(std::mem::size_of::<DirectoryWork>())
            .saturating_add(self.strings_bytes)
            .saturating_add(strings);
        if required > MEMORY_BYTES {
            return Ok(false);
        }
        if self.memory_permit.is_none() {
            // Do not wait while the walker owns a writer transaction. A full
            // or narrower pool selects the existing disk queue instead.
            match self.pool.try_acquire(
                Resources {
                    bytes: MEMORY_BYTES as u64,
                    ..Default::default()
                },
                None,
            ) {
                Ok(permit) => self.memory_permit = Some(permit),
                Err(ResourceError::Busy | ResourceError::Limit { .. }) => return Ok(false),
                Err(error) => return Err(error.into_io().into()),
            }
        }
        if target > capacity {
            self.memory.reserve_exact(target - self.memory.len());
        }
        Ok(true)
    }

    fn release_drained_memory(&mut self) {
        if self.spill.is_some() && self.memory.is_empty() {
            self.memory = VecDeque::new();
            self.memory_permit = None;
        }
    }
}

fn string_bytes(work: &DirectoryWork) -> usize {
    work.path
        .capacity()
        .saturating_add(work.parent.0.capacity())
}
