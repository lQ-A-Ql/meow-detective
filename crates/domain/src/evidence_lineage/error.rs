use crate::structure::CanonicalIdentityError;

#[derive(Debug, thiserror::Error)]
pub enum EvidenceLineageError {
    #[error("evidence lineage field '{field}' must contain bounded nonblank text")]
    InvalidText { field: &'static str },
    #[error("evidence lineage digest '{field}' must contain 64 lowercase hexadecimal characters")]
    InvalidDigest { field: &'static str },
    #[error("evidence lineage requires a registered source revision")]
    UnregisteredRevision,
    #[error("evidence lineage references belong to different cases")]
    CrossCaseReference,
    #[error("evidence lineage collection '{field}' is empty or exceeds its bound")]
    CollectionBound { field: &'static str },
    #[error("evidence lineage collection '{field}' contains a duplicate")]
    Duplicate { field: &'static str },
    #[error("evidence lineage identity does not match its canonical contents")]
    IdentityMismatch,
    #[error("evidence lineage native version is invalid")]
    InvalidNativeVersion,
    #[error("evidence lineage support group has invalid replica or recovery semantics")]
    InvalidSupportGroup,
    #[error("evidence lineage support refers to an input absent from the fixed inputs")]
    MissingFixedInput,
    #[error("evidence lineage semantic content contains an execution-specific receipt")]
    ExecutionSpecificFact,
    #[error("evidence lineage verification kind, scope, or coverage disagree")]
    VerificationScopeMismatch,
    #[error("evidence lineage receipt is bound to a different generation")]
    ReceiptGenerationMismatch,
    #[error("evidence lineage execution subject must be a fact version or target")]
    InvalidExecutionSubject,
    #[error("evidence lineage availability requires at least one explicit gap")]
    MissingAvailabilityGap,
    #[error("evidence lineage query budget is invalid")]
    InvalidQueryBudget,
    #[error("evidence lineage cursor does not match the query and its snapshot")]
    CursorBindingMismatch,
    #[error("evidence lineage cursor progress exceeds its budget or is inconsistent")]
    InvalidCursorProgress,
    #[error(transparent)]
    Identity(#[from] CanonicalIdentityError),
    #[error(transparent)]
    Coverage(#[from] crate::structure::CoverageError),
    #[error(transparent)]
    Ranges(#[from] crate::structure::ByteRangeSetError),
    #[error(transparent)]
    SnapshotReceipt(#[from] crate::structure::SnapshotAnalysisReceiptError),
}
