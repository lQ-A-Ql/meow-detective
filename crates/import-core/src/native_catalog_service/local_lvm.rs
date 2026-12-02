use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use evidence_access::{
    datasource_service::ImageFilesystemCandidate,
    file_service::{preview_lvm_identity_from_datasource, LvmPoolRequestCache, PreviewLvmIdentity},
};
use evidence_core::{
    EvidenceReader, EvidenceReaderFactory, ReaderCapabilities, SharedReaderFactory,
};

/// Single-source LVM mapping keeps every PV read on its caller's admitted
/// factory. Collection LVM mapping remains owned by ImageCollectionPlan.
pub(crate) struct SourceLocalLvmFactory {
    source_path: PathBuf,
    source: SharedReaderFactory,
    identity: PreviewLvmIdentity,
    logical_size: u64,
}

impl SourceLocalLvmFactory {
    pub(crate) fn new(
        source_path: &Path,
        source: SharedReaderFactory,
        candidate: &ImageFilesystemCandidate,
    ) -> io::Result<Self> {
        Ok(Self {
            source_path: source_path.to_owned(),
            source,
            identity: preview_lvm_identity_from_datasource(
                candidate
                    .lvm_identity
                    .as_ref()
                    .ok_or_else(|| io::Error::other("LVM candidate identity is missing"))?,
            ),
            logical_size: candidate
                .length
                .ok_or_else(|| io::Error::other("LVM candidate size is missing"))?,
        })
    }
}

impl EvidenceReaderFactory for SourceLocalLvmFactory {
    fn bind_reader_scope(
        &self,
        scope: std::sync::Arc<dyn evidence_core::reader::ReaderAllocationScope>,
    ) {
        self.source.bind_reader_scope(scope);
    }

    fn reader_scope(
        &self,
    ) -> Option<std::sync::Arc<dyn evidence_core::reader::ReaderAllocationScope>> {
        self.source.reader_scope()
    }

    fn reader_memory_bound(&self) -> u64 {
        self.source.reader_memory_bound()
    }

    fn open_reader(&self) -> io::Result<Box<dyn EvidenceReader>> {
        self.open_reader_with_cancel(&AtomicBool::new(false))
    }

    fn open_reader_with_cancel(&self, cancel: &AtomicBool) -> io::Result<Box<dyn EvidenceReader>> {
        self.source.validate_snapshot()?;
        LvmPoolRequestCache::new().open_volume_with_source_reader(
            &self.source_path,
            &self.identity,
            &mut |path, _| {
                if path != self.source_path {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "Single-source LVM candidate references another input",
                    ));
                }
                self.source.open_reader_with_cancel(cancel)
            },
        )
    }

    fn logical_size(&self) -> u64 {
        self.logical_size
    }

    fn preferred_read_granularity(&self) -> usize {
        self.source.preferred_read_granularity()
    }

    fn capabilities(&self) -> ReaderCapabilities {
        self.source.capabilities()
    }

    fn validate_snapshot(&self) -> io::Result<()> {
        self.source.validate_snapshot()
    }
}
