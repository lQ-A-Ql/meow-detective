use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    path::Path,
};

/// Exclusive ownership of the canonical search generation and its staging state.
/// Keep this handle open until the directory and its publication marker are settled.
pub struct SearchIndexBuildLock {
    _file: File,
}

impl SearchIndexBuildLock {
    pub fn acquire(index_dir: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(index_dir.with_extension("write-lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "a search index build is already active for this source",
            )),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}
