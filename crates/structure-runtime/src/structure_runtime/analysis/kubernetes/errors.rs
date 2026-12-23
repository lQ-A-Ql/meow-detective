use domain::structure::{
    CancellationScope, CapabilityKind, ConflictReason, EvidenceRequirement, MetadataFailure,
    ResourceKind, TargetFailure,
};
use evidence_access::bolt_reader_service::BoltReadError;
use evidence_access::file_service::FileServiceError;
use source_reconstruction::cluster_service::{ClusterServiceError, KubernetesParserError};

use crate::structure_runtime::RuntimeError;

use super::super::database_error;

/// Data-level parse failures are isolated per artifact. Operational, cancellation,
/// revision, and storage failures always bubble up to preserve DAG semantics.
pub(super) fn is_fatal_cluster_error(error: &ClusterServiceError) -> bool {
    match error {
        ClusterServiceError::Cancelled
        | ClusterServiceError::Db(_)
        | ClusterServiceError::Io(_) => true,
        ClusterServiceError::FileRead(_) => true,
        ClusterServiceError::KubernetesParser(KubernetesParserError::Bolt(bolt)) => matches!(
            bolt,
            BoltReadError::Cancelled
                | BoltReadError::Timeout
                | BoltReadError::InputChanged
                | BoltReadError::Io(_)
                | BoltReadError::MissingWorker
                | BoltReadError::WorkerFailed
                | BoltReadError::Budget(_)
                | BoltReadError::Protocol(_)
                | BoltReadError::InvalidResponse
        ),
        ClusterServiceError::KubernetesParser(KubernetesParserError::WorkspaceRequired) => true,
        ClusterServiceError::KubernetesParser(_) => false,
        _ => true,
    }
}

pub(super) fn cluster_error(error: ClusterServiceError) -> RuntimeError {
    match error {
        ClusterServiceError::KubernetesParser(error) => parser_error(error),
        ClusterServiceError::FileRead(error) => file_error(error),
        ClusterServiceError::Db(error) => database_error(error),
        ClusterServiceError::Io(error) => super::super::super::proof_state::classify(error),
        ClusterServiceError::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
        ClusterServiceError::Unsupported => unsupported(),
        _ => RuntimeError::InvalidOutput,
    }
}

pub(super) fn parser_error(error: KubernetesParserError) -> RuntimeError {
    match error {
        KubernetesParserError::Limit { kind, actual, max } => {
            let resource = match kind {
                "artifact bytes" | "audit bytes" | "audit line bytes" | "yaml bytes"
                | "etcd WAL bytes" | "etcd WAL payload" => ResourceKind::Bytes,
                _ => ResourceKind::ActiveWork,
            };
            RuntimeError::resource_limit(resource, actual as u64, max as u64)
        }
        KubernetesParserError::Truncated { .. } => {
            RuntimeError::corrupt(MetadataFailure::Truncated)
        }
        KubernetesParserError::Bolt(error) => match error {
            BoltReadError::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
            BoltReadError::Timeout => RuntimeError::Target(TargetFailure::DeadlineExceeded),
            BoltReadError::Io(error) => super::super::super::proof_state::classify(error),
            BoltReadError::Decode => RuntimeError::corrupt(MetadataFailure::InvalidStructure),
            BoltReadError::InputChanged => RuntimeError::conflicted(ConflictReason::InputChanged),
            BoltReadError::InputLimit
            | BoltReadError::OutputLimit
            | BoltReadError::EntryLimit
            | BoltReadError::DepthLimit => unsupported(),
            BoltReadError::InvalidInput => RuntimeError::InvalidDefinition,
            BoltReadError::Budget(source_kernel::resources::ResourceError::Cancelled) => {
                RuntimeError::cancelled(CancellationScope::Target)
            }
            BoltReadError::InvalidResponse | BoltReadError::Protocol(_) => {
                RuntimeError::InvalidOutput
            }
            BoltReadError::MissingWorker
            | BoltReadError::WorkerFailed
            | BoltReadError::Budget(_) => RuntimeError::Target(TargetFailure::IoUnavailable),
        },
        KubernetesParserError::WorkspaceRequired => RuntimeError::InvalidDefinition,
        _ => RuntimeError::corrupt(MetadataFailure::InvalidStructure),
    }
}

pub(super) fn file_error(error: FileServiceError) -> RuntimeError {
    match error {
        FileServiceError::Db(error) => database_error(error),
        FileServiceError::Io(error) => super::super::super::proof_state::classify(error),
        FileServiceError::NotFound(_) => {
            RuntimeError::missing(EvidenceRequirement::ReferencedContent)
        }
        FileServiceError::Unsupported(_) => unsupported(),
        FileServiceError::Integrity(_) => RuntimeError::corrupt(MetadataFailure::InvalidChecksum),
        _ => RuntimeError::InvalidOutput,
    }
}

pub(super) fn unsupported() -> RuntimeError {
    RuntimeError::unsupported(CapabilityKind::ResourceRecords)
}
