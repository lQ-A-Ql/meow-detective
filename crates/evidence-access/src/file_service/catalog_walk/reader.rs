use super::{BatchReservation, DirectoryResult, DirectoryWork};
use crossbeam_channel::{Receiver, Sender};
use evidence_core::{
    filesystem::{CatalogMemory, CatalogMemoryHold},
    reader::check_read_control,
    FileSystemDiagnostic, FileSystemDiagnosticKind, FileSystemReader,
};
use persistence_sqlite::{DbError, DbResult};
use source_kernel::resources::{
    current_pool, ResourceError, ResourcePermit, ResourcePool, Resources,
};
use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

fn directory_admission_error(
    error: ResourceError,
    purpose: &'static str,
    bytes: usize,
) -> io::Error {
    tracing::debug!(purpose, bytes, ?error, "Catalog directory admission failed");
    error.into_io()
}

pub(super) fn read_directory(
    reader: &dyn FileSystemReader,
    work: DirectoryWork,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> DbResult<DirectoryResult> {
    check_control(cancel, deadline_unix_ms)?;
    let pool = current_pool();
    let mut reservation = BatchReservation::default();
    let outcome = reader.list_catalog_children(
        &work.path,
        &mut CatalogMemory::new(
            &mut |bytes| {
                reservation
                    .grow(&pool, bytes)
                    .map_err(|error| directory_admission_error(error, "directory_entries", bytes))
            },
            &mut |bytes| {
                pool.try_acquire(
                    Resources {
                        bytes: bytes as u64,
                        ..Resources::default()
                    },
                    None,
                )
                .map(|hold| Some(Box::new(hold) as CatalogMemoryHold))
                .map_err(|error| directory_admission_error(error, "directory_scratch", bytes))
            },
        ),
    );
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
        reservation,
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
    let pool = current_pool();
    scope.spawn(move || {
        let _resource_scope = pool.enter();
        while let Ok(directory) = work.recv() {
            if stop.load(Ordering::Acquire) {
                return;
            }
            let outcome =
                directory_cpu(&pool, &stop, cancel, deadline_unix_ms).and_then(|permit| {
                    let outcome =
                        read_directory(reader.as_ref(), directory, cancel, deadline_unix_ms);
                    drop(permit); // A full result channel must never retain CPU admission.
                    outcome
                });
            if stop.load(Ordering::Acquire) {
                return;
            }
            let failed = outcome.is_err();
            if result.send(outcome).is_err() || failed {
                return;
            }
        }
    });
}

fn directory_cpu(
    pool: &ResourcePool,
    stop: &AtomicBool,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> DbResult<ResourcePermit> {
    let changes = pool.changes();
    loop {
        let observed = changes.version();
        check_control(cancel, deadline_unix_ms)?;
        if stop.load(Ordering::Acquire) {
            return Err(DbError::ReadCancelled);
        }
        match pool.try_acquire(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            None,
        ) {
            Ok(permit) => return Ok(permit),
            Err(ResourceError::Busy) => {
                if !pool.active() {
                    return Err(ResourceError::Cancelled.into_io().into());
                }
                changes.wait_for_change(observed, std::time::Duration::from_millis(10));
            }
            Err(error) => return Err(error.into_io().into()),
        }
    }
}

pub(crate) fn check_control(cancel: &AtomicBool, deadline_unix_ms: Option<u64>) -> DbResult<()> {
    check_read_control(cancel, deadline_unix_ms).map_err(|error| match error.kind() {
        io::ErrorKind::Interrupted => DbError::ReadCancelled,
        io::ErrorKind::TimedOut => DbError::ReadTimedOut,
        _ => DbError::Io(error),
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/file_service/catalog_walk_cpu.rs"]
mod tests;
