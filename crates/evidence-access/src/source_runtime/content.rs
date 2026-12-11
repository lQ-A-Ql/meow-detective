use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use domain::DataSourceKind;

mod registered;
mod snapshot_factory;
mod snapshot_reader;
pub use registered::{acquire_catalog_scope, load_registered_content, persist_registered_content};
pub(crate) use registered::{physical_backing_paths, physical_manifest_sha256};
pub(crate) use registered::{prepare_registered_content, PreparedContent};
pub use snapshot_factory::SnapshotFactory;
pub(crate) use snapshot_reader::SnapshotReader;

#[derive(Debug, thiserror::Error)]
pub enum ContentError {
    #[error("source metadata access failed: {0}")]
    Io(#[source] std::io::Error),
    #[error("source metadata identity is invalid")]
    InvalidIdentity,
    #[error("source metadata changed since planning")]
    Changed,
    #[error("source preparation cancelled")]
    Cancelled,
}

impl From<std::io::Error> for ContentError {
    fn from(error: std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::Interrupted {
            Self::Cancelled
        } else {
            Self::Io(error)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceContent {
    pub source_path: String,
    pub source_kind: DataSourceKind,
    pub logical_size: u64,
    pub snapshot: super::snapshot::SourceSnapshot,
}

impl SourceContent {
    pub(crate) fn estimated_bytes() -> u64 {
        64 * 1024
    }

    pub fn validate(&self) -> Result<(), ContentError> {
        if self.source_path.is_empty() || !self.snapshot.contains(Path::new(&self.source_path)) {
            return Err(ContentError::InvalidIdentity);
        }
        Ok(())
    }

    pub fn validate_snapshot(&self, cancel: &AtomicBool) -> Result<(), ContentError> {
        check_cancel(cancel)?;
        self.validate()?;
        self.snapshot.validate().map_err(|_| ContentError::Changed)
    }

    pub fn metadata_identity(&self) -> String {
        self.snapshot.metadata_identity()
    }
}

pub fn capture(
    path: &Path,
    kind: &DataSourceKind,
    cancel: &AtomicBool,
) -> Result<SourceContent, ContentError> {
    check_cancel(cancel)?;
    let factory = super::open_factory_with_cancel(path, kind, cancel)?;
    capture_factory(path, kind, &factory, cancel)
}

pub fn capture_factory(
    path: &Path,
    kind: &DataSourceKind,
    factory: &evidence_core::SharedReaderFactory,
    cancel: &AtomicBool,
) -> Result<SourceContent, ContentError> {
    check_cancel(cancel)?;
    factory.validate_snapshot()?;
    let snapshot = super::snapshot::SourceSnapshot::capture_images(&[
        crate::datasource_service::LvmDiscoverySource::new(path, kind.clone()),
    ])?;
    let content = SourceContent {
        source_path: path.canonicalize()?.to_string_lossy().into_owned(),
        source_kind: kind.clone(),
        logical_size: factory.logical_size(),
        snapshot,
    };
    content.validate_snapshot(cancel)?;
    factory.validate_snapshot()?;
    Ok(content)
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), ContentError> {
    if cancel.load(Ordering::Acquire) {
        return Err(ContentError::Cancelled);
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/source_content.rs"]
mod tests;
