use thiserror::Error;

#[derive(Debug, Error)]
pub enum PartitionBuildError {
    #[error("No filesystem candidate matches partition {0}")]
    MissingCandidate(usize),
    #[error("Filesystem reader initialization failed")]
    Reader(#[source] std::io::Error),
}
