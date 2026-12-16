use super::DirectoryWork;
use persistence_source::staging::DirectoryQueueEntry;
use persistence_source::staging::DirectoryQueueSpill;
use persistence_sqlite::DbResult;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

const MEMORY_BYTES: usize = 4 * 1024 * 1024;

pub(super) struct DirectoryQueue {
    memory: VecDeque<DirectoryWork>,
    bytes: usize,
    spill: Option<DirectoryQueueSpill>,
    workspace: PathBuf,
}

impl DirectoryQueue {
    pub(super) fn new(workspace: &Path) -> Self {
        Self {
            memory: VecDeque::new(),
            bytes: 0,
            spill: None,
            workspace: workspace.into(),
        }
    }

    pub(super) fn push(&mut self, work: DirectoryWork) -> DbResult<()> {
        let bytes = std::mem::size_of::<DirectoryWork>() + work.path.len() + work.parent.0.len();
        if self.spill.is_none() && self.bytes.saturating_add(bytes) <= MEMORY_BYTES {
            self.bytes += bytes;
            self.memory.push_back(work);
            return Ok(());
        }
        if self.spill.is_none() {
            self.spill = Some(DirectoryQueueSpill::new(&self.workspace)?);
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
            self.bytes -=
                std::mem::size_of::<DirectoryWork>() + work.path.len() + work.parent.0.len();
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
}
