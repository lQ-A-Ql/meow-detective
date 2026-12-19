use super::{
    queue::DirectoryQueue, reader, BatchReservation, CatalogBatch, DirectoryResult, DirectoryWork,
    ReaderSource, WalkSettings,
};
use crate::file_service::{catalog_entry, EnumerationStats};
use domain::FileEntryId;
use evidence_core::FsNode;
use infrastructure::constants::FILE_INSERT_BATCH_SIZE;
use persistence_sqlite::{DbError, DbResult};
use source_kernel::resources::{current_pool, ResourcePool};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

pub struct CatalogWalker<'a> {
    settings: WalkSettings<'a>,
    source: ReaderSource<'a>,
    queue: DirectoryQueue,
    pool: ResourcePool,
    parent: FileEntryId,
    depth: u32,
    children: std::vec::IntoIter<FsNode>,
    child_reservation: BatchReservation,
    stats: EnumerationStats,
    stop: Arc<AtomicBool>,
}

impl<'a> CatalogWalker<'a> {
    pub(crate) fn write_admission(&self) -> impl FnMut(usize) -> std::io::Result<()> + 'static {
        let pool = self.pool.clone();
        let mut reservation = BatchReservation::default();
        move |bytes| {
            reservation.grow(&pool, bytes).map_err(|error| {
                if pool.active() {
                    error
                } else {
                    source_kernel::resources::ResourceError::Cancelled
                }
                .into_io()
            })
        }
    }

    pub(super) fn new(
        settings: WalkSettings<'a>,
        source: ReaderSource<'a>,
        stop: Arc<AtomicBool>,
    ) -> DbResult<Self> {
        let pool = current_pool();
        let mut queue = DirectoryQueue::new(settings.workspace, pool.clone());
        queue.push(DirectoryWork {
            parent: settings.root.clone(),
            path: settings.root_path.clone(),
            depth: 0,
        })?;
        Ok(Self {
            parent: settings.root.clone(),
            settings,
            source,
            queue,
            pool,
            stop,
            depth: 0,
            children: Vec::new().into_iter(),
            child_reservation: BatchReservation::default(),
            stats: EnumerationStats {
                file_count: 0,
                dir_count: 1,
                total_size: 0,
                warnings: Vec::new(),
                diagnostics: Vec::new(),
            },
        })
    }

    pub fn next_batch(&mut self) -> DbResult<Option<CatalogBatch>> {
        reader::check_control(self.settings.cancel, self.settings.deadline_unix_ms)?;
        let mut batch = CatalogBatch::new();
        while batch.len() < FILE_INSERT_BATCH_SIZE {
            if let Some(node) = self.children.as_slice().first() {
                reader::check_control(self.settings.cancel, self.settings.deadline_unix_ms)?;
                if matches!(node.name.as_str(), "." | "..") {
                    self.children.next();
                    continue;
                }
                if !batch.admit(&self.pool, node, self.settings.source, &self.parent)? {
                    break;
                }
                let node = self.children.next().expect("catalog child was inspected");
                let id = FileEntryId(uuid::Uuid::new_v4().to_string());
                if node.is_dir {
                    let depth = self.depth.saturating_add(1);
                    if depth > 256 || node.path.len() > 60 * 1024 {
                        return Err(DbError::System(
                            "Filesystem directory traversal limit exceeded".into(),
                        ));
                    }
                    self.queue.push(DirectoryWork {
                        parent: id.clone(),
                        path: node.path.clone(),
                        depth,
                    })?;
                    self.stats.dir_count += 1;
                } else {
                    self.stats.file_count += 1;
                    self.stats.total_size = self.stats.total_size.saturating_add(node.size);
                }
                batch.push(catalog_entry::child(
                    self.settings.source,
                    &self.parent,
                    &id,
                    &node,
                ));
                if let Some(progress) = self.settings.progress {
                    let entries = self.stats.file_count + self.stats.dir_count - 1;
                    if entries.is_multiple_of(100) {
                        progress(entries, self.stats.total_size)
                    }
                }
                continue;
            }
            self.children = Vec::new().into_iter();
            self.child_reservation = BatchReservation::default();
            let Some(directory) = self.next_directory()? else {
                break;
            };
            self.parent = directory.work.parent;
            self.depth = directory.work.depth;
            for diagnostic in directory.diagnostics {
                self.stats.warnings.push(diagnostic.message.clone());
                self.stats.diagnostics.push(diagnostic);
            }
            self.children = directory.children.into_iter();
            self.child_reservation = directory.reservation;
        }
        if batch.len() < FILE_INSERT_BATCH_SIZE {
            if let Some(progress) = self.settings.progress {
                progress(
                    self.stats.file_count + self.stats.dir_count - 1,
                    self.stats.total_size,
                );
            }
        }
        reader::check_control(self.settings.cancel, self.settings.deadline_unix_ms)?;
        Ok((!batch.is_empty()).then_some(batch))
    }

    fn next_directory(&mut self) -> DbResult<Option<DirectoryResult>> {
        match &mut self.source {
            ReaderSource::Borrowed(filesystem) => self
                .queue
                .pop()?
                .map(|work| {
                    reader::read_directory(
                        *filesystem,
                        work,
                        self.settings.cancel,
                        self.settings.deadline_unix_ms,
                    )
                })
                .transpose(),
            ReaderSource::Workers {
                sender,
                receiver,
                workers,
                active,
            } => {
                while *active < *workers {
                    let Some(work) = self.queue.pop()? else { break };
                    sender
                        .send(work)
                        .map_err(|_| DbError::System("Catalog reader queue closed".into()))?;
                    *active += 1;
                }
                if *active == 0 {
                    return Ok(None);
                }
                loop {
                    reader::check_control(self.settings.cancel, self.settings.deadline_unix_ms)?;
                    match receiver.recv_timeout(Duration::from_millis(50)) {
                        Ok(result) => {
                            *active -= 1;
                            return result.map(Some);
                        }
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                        Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                            return Err(DbError::System(
                                "Catalog readers stopped before completion".into(),
                            ));
                        }
                    }
                }
            }
        }
    }

    pub(super) fn into_stats(mut self) -> EnumerationStats {
        std::mem::replace(
            &mut self.stats,
            EnumerationStats {
                file_count: 0,
                dir_count: 0,
                total_size: 0,
                warnings: Vec::new(),
                diagnostics: Vec::new(),
            },
        )
    }
}

impl Drop for CatalogWalker<'_> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
