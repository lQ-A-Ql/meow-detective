use thiserror::Error;

#[derive(Debug, Error)]
pub enum KubernetesParserError {
    #[error("Bolt decoding needs an explicit workspace")]
    WorkspaceRequired,
    #[error("{0}")]
    Bolt(#[from] evidence_access::bolt_reader_service::BoltReadError),
    #[error("Kubernetes parser limit exceeded for {kind}: {actual} > {max}")]
    Limit {
        kind: &'static str,
        actual: usize,
        max: usize,
    },
    #[error("invalid Kubernetes YAML at line {line}: {reason}")]
    InvalidYaml { line: usize, reason: String },
    #[error("invalid Kubernetes audit JSON at line {line}: {source}")]
    InvalidAuditJson {
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error("Kubernetes text artifact is not valid UTF-8")]
    InvalidText,
    #[error("invalid Kubernetes binary structure at offset {offset}: {reason}")]
    InvalidBinary { offset: u64, reason: String },
    #[error("truncated Kubernetes binary structure at offset {offset}: {context}")]
    Truncated { offset: u64, context: &'static str },
}

impl domain::error::ServiceErrorCategory for KubernetesParserError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::WorkspaceRequired => domain::error::ErrorCategory::Validation,
            Self::Bolt(error) => error.category(),
            _ => domain::error::ErrorCategory::Parser,
        }
    }
}

pub type Result<T> = std::result::Result<T, KubernetesParserError>;
