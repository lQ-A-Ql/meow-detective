mod cursor;
mod error;
mod evaluator;
mod page;
mod projection;
mod query;
mod support;
mod traversal;

use domain::evidence_lineage::{LineagePage, LineagePageSizing, LineageReadRequest};
use source_kernel::source_db::ActiveCase;

pub use crate::evidence_lineage::{
    checkpoint_for_intent, drain, prepare, recover, recover_pending_for_run, stage_in_transaction,
    LineageBinding, LineageCheckpoint, LineageDrainReport, LineageManifest, LineageOrigin,
    LineagePageCursor, LineagePublicationError, LineagePublicationResult, LineageVerification,
    PreparedLineage, RecoveredLineage, RunLineageRecoveryReport, NATIVE_LINEAGE_PROJECTION,
};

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
        sizing: LineagePageSizing,
    ) -> Result<LineagePage> {
        query::get(self, active, request, sizing)
    }
}
