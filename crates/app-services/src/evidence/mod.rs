mod catalog;
mod extraction;
mod hex_search;
mod media;
mod preview;
mod service;
mod session;
mod sources;

pub use catalog::{children, jump, metadata, rows, tree, EvidenceContext};
pub use evidence_access::file_service::{
    clear_e01_reader_cache_for_case, CaseFileExtractionRequest, FileExtractionDestinationScope,
    FileExtractionProgressPhase, FileExtractionProgressUpdate, HexScanOutcome, HexScanProgress,
};
pub use extraction::resolve_managed_export_destination;
pub use service::EvidenceService;
pub use service::FileServiceError;
pub use service::PreviewRuntimeRegistry;
pub use sources::{recent, rename, sources};
