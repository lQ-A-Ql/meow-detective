use super::{DirectoryResult, DirectoryWork};
use crossbeam_channel::{Receiver, Sender};
use evidence_core::{
    reader::check_read_control, FileSystemDiagnostic, FileSystemDiagnosticKind, FileSystemReader,
};
use persistence_sqlite::{DbError, DbResult};
use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(super) fn read_directory(
    reader: &dyn FileSystemReader,
    work: DirectoryWork,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> DbResult<DirectoryResult> {
    check_control(cancel, deadline_unix_ms)?;
    let outcome = reader.list_children(&work.path);
    check_control(cancel, deadline_unix_ms)?;
    let (children, unreadable) = match outcome {
        Ok(children) => (children, None),
        Err(error) if is_directory_access_denied(&error) => (
            Vec::new(),
            Some(FileSystemDiagnostic::new(
                FileSystemDiagnosticKind::DirectoryUnreadable,
                format!("Directory '{}' is unreadable: {error}", work.path),
            )),
        ),
        Err(error) => return Err(error.into()),
    };
    let diagnostics = reader
        .take_diagnostics()
        .into_iter()
        .chain(unreadable)
        .map(|diagnostic| diagnostic.with_default_path(&work.path))
        .collect();
    Ok(DirectoryResult {
        work,
        children,
        diagnostics,
    })
}

fn is_directory_access_denied(error: &io::Error) -> bool {
    match error.raw_os_error() {
        None => false,
        Some(_) if error.kind() == io::ErrorKind::PermissionDenied => true,
        #[cfg(windows)]
        Some(code) => {
            use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
            matches!(code as u32, ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
        }
        #[cfg(not(windows))]
        Some(_) => false,
    }
}

pub(super) fn spawn<'scope, 'env>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    work: Receiver<DirectoryWork>,
    result: Sender<DbResult<DirectoryResult>>,
    reader: Box<dyn FileSystemReader + Send>,
    stop: Arc<AtomicBool>,
    cancel: &'env AtomicBool,
    deadline_unix_ms: Option<u64>,
) {
    scope.spawn(move || {
        while let Ok(directory) = work.recv() {
            if stop.load(Ordering::Acquire) {
                return;
            }
            let outcome = read_directory(reader.as_ref(), directory, cancel, deadline_unix_ms);
            let failed = outcome.is_err();
            if result.send(outcome).is_err() || failed {
                return;
            }
        }
    });
}

pub(crate) fn check_control(cancel: &AtomicBool, deadline_unix_ms: Option<u64>) -> DbResult<()> {
    check_read_control(cancel, deadline_unix_ms).map_err(|error| match error.kind() {
        io::ErrorKind::Interrupted => DbError::ReadCancelled,
        io::ErrorKind::TimedOut => DbError::ReadTimedOut,
        _ => DbError::Io(error),
    })
}
