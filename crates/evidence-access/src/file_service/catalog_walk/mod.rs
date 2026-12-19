use super::EnumerationStats;
use crossbeam_channel::{bounded, Receiver, Sender};
use domain::{DataSourceId, FileEntryId};
use evidence_core::{FileSystemDiagnostic, FileSystemReader, FsNode};
use persistence_source::store::{CatalogStreamError, StorageError};
use persistence_sqlite::{DbError, DbResult};
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

mod batch;
mod producer;
mod queue;
mod reader;
pub(crate) use batch::BatchReservation;
pub use batch::{CatalogBatch, CatalogBatchIter};
pub use producer::CatalogWalker;
pub(crate) use reader::check_control;

#[cfg(test)]
#[path = "../../../tests/unit/file_service/catalog_walk.rs"]
mod tests;

pub type FilesystemFactory =
    Arc<dyn Fn() -> DbResult<Box<dyn FileSystemReader + Send>> + Send + Sync>;

pub struct WalkSettings<'a> {
    pub source: &'a DataSourceId,
    pub root: FileEntryId,
    pub root_path: String,
    pub workspace: &'a Path,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
    pub progress: Option<&'a dyn Fn(u64, u64)>,
}

pub enum WalkReader<'a> {
    Borrowed(&'a dyn FileSystemReader),
    Prepared {
        readers: Vec<Box<dyn FileSystemReader + Send>>,
    },
}

struct DirectoryWork {
    parent: FileEntryId,
    path: String,
    depth: u32,
}

struct DirectoryResult {
    work: DirectoryWork,
    children: Vec<FsNode>,
    diagnostics: Vec<FileSystemDiagnostic>,
    reservation: BatchReservation,
}

enum ReaderSource<'a> {
    Borrowed(&'a dyn FileSystemReader),
    Workers {
        sender: Sender<DirectoryWork>,
        receiver: Receiver<DbResult<DirectoryResult>>,
        workers: usize,
        active: usize,
    },
}

pub fn with_catalog_walk<T>(
    settings: WalkSettings<'_>,
    source: WalkReader<'_>,
    action: impl FnOnce(&mut CatalogWalker<'_>) -> DbResult<T>,
) -> DbResult<(T, EnumerationStats)> {
    reader::check_control(settings.cancel, settings.deadline_unix_ms)?;
    let stop = Arc::new(AtomicBool::new(false));
    match source {
        WalkReader::Borrowed(reader) => {
            let mut walker = CatalogWalker::new(settings, ReaderSource::Borrowed(reader), stop)?;
            let result = action(&mut walker)?;
            Ok((result, walker.into_stats()))
        }
        WalkReader::Prepared { readers } => std::thread::scope(|scope| {
            let workers = readers.len();
            if workers == 0 {
                return Err(persistence_sqlite::DbError::System(
                    "Catalog enumeration requires an admitted reader".into(),
                ));
            }
            let (work_tx, work_rx) = bounded(workers);
            let (result_tx, result_rx) = bounded(workers);
            for reader in readers {
                reader::spawn(
                    scope,
                    work_rx.clone(),
                    result_tx.clone(),
                    reader,
                    stop.clone(),
                    settings.cancel,
                    settings.deadline_unix_ms,
                );
            }
            drop(work_rx);
            drop(result_tx);
            let source = ReaderSource::Workers {
                sender: work_tx,
                receiver: result_rx,
                workers,
                active: 0,
            };
            let mut walker = CatalogWalker::new(settings, source, stop)?;
            let result = action(&mut walker)?;
            Ok((result, walker.into_stats()))
        }),
    }
}

pub fn progress_percent(entries: u64) -> u32 {
    (entries.saturating_mul(100) / entries.saturating_add(1000)).min(99) as u32
}

pub(super) fn stream_error(error: CatalogStreamError<DbError>) -> DbError {
    match error {
        CatalogStreamError::Storage(StorageError::Io(error)) => error.into(),
        CatalogStreamError::Storage(error) => DbError::System(error.to_string()),
        CatalogStreamError::Producer(error) => error,
    }
}
