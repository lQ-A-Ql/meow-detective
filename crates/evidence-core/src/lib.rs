#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod carving;
pub mod filesystem;
pub mod image;
pub mod probe;
pub mod reader;
pub mod volume;

pub use filesystem::{
    ArchiveFsReader, FileRangeMode, FileSeekMode, FileSystemDiagnostic, FileSystemDiagnosticKind,
    FileSystemDirectoryLocator, FileSystemFileLocator, FileSystemReadCapabilities,
    FileSystemReadMetrics, FileSystemReader, FsNode, LogicalFsReader, ReadSeek,
};
pub use image::{
    list_local_disks, Iso9660Reader, LocalDiskInfo, LocalDiskReader, RawImageOpenPlan,
    RawImageReader,
};
pub use probe::{probe, ProbeResult};
pub use reader::{
    EvidenceReader, EvidenceReaderFactory, PartitionWindowReader, ReaderCapabilities, ReaderInfo,
    SharedReaderFactory, MAGIC_HEADER_LIMIT,
};

mod text_content;
pub use text_content::{classify_text_bytes, TextContentStatus, CONTENT_SNIFF_BYTES};
