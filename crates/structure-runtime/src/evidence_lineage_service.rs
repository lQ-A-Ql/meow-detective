mod cursor;
mod display;
mod error;
mod evaluator;
mod page;
mod projection;
mod query;
mod traversal;

use domain::evidence_lineage::LineageReadRequest;
use source_kernel::active_case::ActiveCase;
use transport::dto::evidence_lineage::EvidenceLineagePageDto;

pub use error::EvidenceLineageQueryError;
type Result<T> = std::result::Result<T, EvidenceLineageQueryError>;

/// Retain this service for the application session to preserve pagination cursors.
#[derive(Default)]
pub struct EvidenceLineageService {
    cursors: cursor::CursorStore,
}

impl EvidenceLineageService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(
        &self,
        active: &ActiveCase,
        request: &LineageReadRequest,
    ) -> Result<EvidenceLineagePageDto> {
        query::get(self, active, request)
    }
}
