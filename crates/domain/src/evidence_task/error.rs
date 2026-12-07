#[derive(Debug, thiserror::Error)]
pub enum TaskInputError {
    #[error("task source revision is incomplete")]
    InvalidSourceRevision,
    #[error("task input belongs to a different case")]
    WrongCase,
    #[error("task file reference must identify a catalog file")]
    NotFile,
    #[error("task file reference is invalid: {0}")]
    FileReference(#[from] crate::evidence_lineage::EvidenceLineageError),
    #[error("carving range exceeds the task budget")]
    InvalidCarvingRange,
    #[error("registry search input is invalid")]
    InvalidRegistrySearch,
}
