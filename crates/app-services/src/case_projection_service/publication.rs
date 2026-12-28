use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::{CaseReadAccess, DbError, DbResult};

use super::followups;

/// Unmanaged cases have no scheduled projection work. A read may compute a
/// live view there, but it must not label that view as a published bundle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Visibility {
    Unmanaged,
    Pending,
    Published(i64),
}

pub(crate) fn visibility(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &str,
) -> DbResult<Visibility> {
    let repo = StructureLifecycleRepo::new(connection);
    if repo.has_pending_case_projection(case_id)? {
        return Ok(Visibility::Pending);
    }
    let publication = repo.case_projection_publication(case_id)?;
    if matches!(publication, Some((_, _, false))) {
        return Ok(Visibility::Pending);
    }
    let inputs = followups::capture(connection, root, case_id)?;
    if !followups::pending_sources(connection, case_id, &inputs.sources)?.is_empty()
        || repo.has_pending_case_projection(case_id)?
        || repo.case_projection_publication(case_id)? != publication
    {
        return Ok(Visibility::Pending);
    }
    match publication {
        Some((generation, identity, _)) if identity == followups::identity(&inputs)? => {
            Ok(Visibility::Published(generation))
        }
        Some(_) => Ok(Visibility::Pending),
        None => Ok(Visibility::Unmanaged),
    }
}

impl Visibility {
    pub(crate) fn require_readable(self) -> DbResult<Self> {
        match self {
            Self::Pending => Err(DbError::SourceRevisionChanged),
            _ => Ok(self),
        }
    }

    pub(crate) fn require_same(self, current: Self) -> DbResult<()> {
        if self == current {
            Ok(())
        } else {
            Err(DbError::SourceRevisionChanged)
        }
    }
}

/// OS ownership spans the native stores; the persisted publication flag
/// survives a failed build or process exit independently of the file handle.
pub(crate) struct ProjectionWriter<'a> {
    root: &'a Path,
    _lock: File,
}

impl ProjectionWriter<'_> {
    pub(crate) fn root(&self) -> &Path {
        self.root
    }
}

pub(super) fn lock_writer(root: &Path) -> std::io::Result<ProjectionWriter<'_>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("case-projections.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(ProjectionWriter { root, _lock: file }),
        Err(TryLockError::WouldBlock) => Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "case projections are already being built",
        )),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/case_projection_writer.rs"]
mod tests;
