use super::{DirectoryResult, DirectoryWork, FilesystemFactory};
use crossbeam_channel::{Receiver, Sender};
use evidence_core::FileSystemReader;
use persistence_sqlite::{DbError, DbResult};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub(super) fn read_directory(
    reader: &dyn FileSystemReader,
    work: DirectoryWork,
) -> DbResult<DirectoryResult> {
    let children = reader.list_children(&work.path)?;
    let diagnostics = reader
        .take_diagnostics()
        .into_iter()
        .map(|diagnostic| diagnostic.with_default_path(&work.path))
        .collect();
    Ok(DirectoryResult {
        work,
        children,
        diagnostics,
    })
}

pub(super) fn spawn<'scope, 'env>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    work: Receiver<DirectoryWork>,
    result: Sender<DbResult<DirectoryResult>>,
    factory: FilesystemFactory,
    stop: Arc<AtomicBool>,
) {
    scope.spawn(move || {
        let reader = match factory() {
            Ok(reader) => reader,
            Err(error) => {
                let _ = result.send(Err(error));
                return;
            }
        };
        while let Ok(directory) = work.recv() {
            if stop.load(Ordering::Acquire) {
                return;
            }
            let outcome = read_directory(reader.as_ref(), directory);
            let failed = outcome.is_err();
            if result.send(outcome).is_err() || failed {
                return;
            }
        }
    });
}

pub(super) fn cancelled(cancel: &AtomicBool) -> DbResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err(DbError::System("Enumeration cancelled".into()))
    } else {
        Ok(())
    }
}
