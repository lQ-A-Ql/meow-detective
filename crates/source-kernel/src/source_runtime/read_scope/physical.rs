use std::{
    io,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use domain::structure::canonical_identity_digest;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::PhysicalFile;
#[cfg(unix)]
struct PhysicalFile(std::fs::File);

pub(super) fn file_identity(path: &std::path::Path) -> io::Result<Vec<u8>> {
    #[cfg(windows)]
    {
        windows::file_identity(path)
    }
    #[cfg(unix)]
    {
        PhysicalFile::open(path)?.identity()
    }
}

pub(super) fn file_observation(path: &std::path::Path) -> io::Result<(std::fs::Metadata, Vec<u8>)> {
    #[cfg(windows)]
    {
        windows::file_observation(path)
    }
    #[cfg(unix)]
    {
        let file = PhysicalFile::open(path)?;
        let metadata = file.as_file().metadata()?;
        let identity = native_identity(&metadata);
        Ok((metadata, identity))
    }
}

pub(super) struct PhysicalScope {
    files: Vec<(PhysicalFile, Vec<u8>)>,
    failed: AtomicBool,
    _permit: crate::resource_budget::ResourcePermit,
}

impl PhysicalScope {
    pub(super) fn files(&self) -> impl Iterator<Item = &std::fs::File> {
        self.files.iter().map(|(file, _)| file.as_file())
    }

    pub(super) fn acquire(paths: &[PathBuf]) -> io::Result<Self> {
        let permit = crate::resource_budget::global_pool()
            .acquire(
                crate::resource_budget::Resources {
                    handles: paths.len() as u64,
                    bytes: paths.len() as u64 * 4096,
                    ..Default::default()
                },
                None,
            )
            .map_err(crate::resource_budget::ResourceError::into_io)?;
        let files = paths
            .iter()
            .map(|path| {
                let file = PhysicalFile::open(path)?;
                let identity = file.identity()?;
                Ok((file, identity))
            })
            .collect::<io::Result<Vec<_>>>()?;
        Ok(Self {
            files,
            failed: AtomicBool::new(false),
            _permit: permit,
        })
    }

    pub(super) fn fingerprint(&self) -> io::Result<String> {
        let identities = self
            .files
            .iter()
            .map(|(_, identity)| identity)
            .collect::<Vec<_>>();
        canonical_identity_digest("physical-read-scope-v1", &identities).map_err(io::Error::other)
    }

    pub(super) fn validate(&self) -> io::Result<()> {
        self.validate_epoch()?;
        for (file, expected) in &self.files {
            if file.identity()? != *expected {
                self.failed.store(true, Ordering::Release);
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    super::super::lease::SourceInvalidated,
                ));
            }
        }
        Ok(())
    }

    pub(super) fn validate_epoch(&self) -> io::Result<()> {
        if self.failed.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                super::super::lease::SourceInvalidated,
            ));
        }
        Ok(())
    }
}

#[cfg(unix)]
impl PhysicalFile {
    fn as_file(&self) -> &std::fs::File {
        &self.0
    }

    fn open(path: &std::path::Path) -> io::Result<Self> {
        std::fs::File::open(path).map(Self)
    }

    fn identity(&self) -> io::Result<Vec<u8>> {
        Ok(native_identity(&self.0.metadata()?))
    }
}

#[cfg(unix)]
fn native_identity(metadata: &std::fs::Metadata) -> Vec<u8> {
    use std::os::unix::fs::MetadataExt;
    [
        metadata.dev(),
        metadata.ino(),
        metadata.len(),
        metadata.ctime() as u64,
        metadata.ctime_nsec() as u64,
        metadata.mtime() as u64,
        metadata.mtime_nsec() as u64,
    ]
    .into_iter()
    .flat_map(u64::to_le_bytes)
    .collect()
}
