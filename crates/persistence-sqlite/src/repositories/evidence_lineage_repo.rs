mod adjacency;
mod analysis_input;
pub mod archive;
mod audit;
mod availability;
mod availability_versions;
mod execution;
mod execution_activity;
mod execution_range;
mod execution_snapshot;
mod execution_validation;
mod heads;
mod investigation_links;
mod pages;
mod prepared_projection;
mod projection_cache;
mod projection_claims;
mod projection_execution;
mod projection_intents;
mod projection_publication;
mod projection_query;
mod projection_records;
mod projection_registration;
mod projection_session;
mod projection_validation;
mod query;
mod receipt_validation;
mod receipts;
mod records;
mod reference_validation;
mod references;
mod report_publication;
mod sealed_pages;
mod snapshot_evidence;
mod snapshots;
mod storage;
mod support;
mod versions;

pub use pages::{LineagePage, LineagePageCursor, LineagePageRequest};
pub use prepared_projection::{PreparedProjectionBatch, PreparedProjectionItem};
pub use projection_cache::ProjectionExecutionCache;
pub use projection_execution::{
    ExecutionBinding, ProjectionExecutionAuthority, NATIVE_EXECUTION_PROJECTION,
};
pub use projection_records::{
    ProjectionClaim, ProjectionIntent, ProjectionProgress, ProjectionRequest, ProjectionState,
};
pub use projection_session::{
    ProjectionPageCommit, ProjectionSession, NATIVE_INVESTIGATION_PROJECTION,
};
pub use records::{
    AdjacencyQuery, AssertionHeadChange, AssertionPublication, AssertionPublicationResult,
    AssertionVersionRecord, EvidenceSupportLink, HeadExpectation,
};
pub use report_publication::{ReportArchiveProof, ReportPublication, ReportSourceBinding};
pub use sealed_pages::{
    SealedLineageCursor, SealedLineageFact, SealedLineagePage, SnapshotProjectionEvidence,
    SnapshotProjectionPage, VerifiedLineagePage,
};
pub use snapshot_evidence::{AnalysisRecordSetVerifier, SnapshotExecutionEvidence};

use domain::evidence_lineage::EvidenceLineageError;
use rusqlite::Connection;

pub const MAX_LINEAGE_RECORD_BYTES: usize = 256 * 1024;
pub const MAX_LINEAGE_PAGE_BYTES: u32 = 4 * 1024 * 1024;
pub const MAX_LINEAGE_PAGE_ROWS: u16 = 256;
pub type LineageRepoResult<T> = Result<T, LineageRepoError>;

#[derive(Debug, thiserror::Error)]
pub enum LineageRepoError {
    #[error(transparent)]
    Database(#[from] crate::DbError),
    #[error(transparent)]
    Model(#[from] EvidenceLineageError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Receipt(#[from] super::structure_receipt_repo::StructureReceiptError),
    #[error("lineage immutable content conflicts: {0}")]
    Conflict(&'static str),
    #[error("lineage record is missing: {0}")]
    NotFound(&'static str),
    #[error("lineage binding is invalid: {0}")]
    Binding(&'static str),
    #[error("lineage source revision is no longer current")]
    StaleRevision,
    #[error("assertion head no longer matches the expected version")]
    HeadConflict,
    #[error("lineage archive registrations changed during preparation")]
    ArchiveHistoryChanged,
    #[error("projection lease is no longer current")]
    LostProjectionOwner,
    #[error("lineage record is invalid: {0}")]
    Invalid(&'static str),
    #[error("lineage storage bound was exceeded: {0}")]
    Limit(&'static str),
    #[error("lineage query cursor or snapshot does not match")]
    InvalidCursor,
}

impl From<rusqlite::Error> for LineageRepoError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(crate::DbError::Sqlite(error))
    }
}

impl From<serde_json::Error> for LineageRepoError {
    fn from(_: serde_json::Error) -> Self {
        Self::Invalid("stored JSON")
    }
}

pub struct EvidenceLineageRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    archive: std::cell::OnceCell<Box<dyn archive::ArchiveRead>>,
    archive_versions:
        std::cell::RefCell<Option<(String, std::rc::Rc<archive::HistoricalVersionLookup>)>>,
    archive_scans: std::cell::RefCell<Option<std::rc::Rc<archive::HistoricalScanLookup>>>,
    registrations: std::cell::RefCell<Option<archive::RegistrationCache>>,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> EvidenceLineageRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            archive: std::cell::OnceCell::new(),
            archive_versions: Default::default(),
            archive_scans: Default::default(),
            registrations: std::cell::RefCell::default(),
            mode: std::marker::PhantomData,
        }
    }
}
