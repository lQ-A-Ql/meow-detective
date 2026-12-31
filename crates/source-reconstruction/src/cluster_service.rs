use thiserror::Error;

mod audit_parser;
mod etcd_bolt;
mod etcd_wal;
mod kubeconfig_parser;
mod kubernetes_analysis;
mod kubernetes_analysis_pages;
mod kubernetes_dispatch;
mod kubernetes_identity;
mod kubernetes_inventory;
mod kubernetes_parser_error;
mod kubernetes_read;
mod kubernetes_yaml;
mod manifest_parser;
mod network_parser;
mod resource_projection;
mod topology_projection;

mod kubernetes_paths;

pub use domain::{TopologyMemberRole, TopologyScopeKind};
pub use kubernetes_paths::{classify_kubernetes_path, KubernetesArtifactKind};
pub use topology_projection::{
    observe_source_topology, SourceTopologyFacts, TopologyAssertionRecord,
};

pub use audit_parser::{
    parse_kubernetes_audit_log, KubernetesAuditEvent, KubernetesAuditIndicator,
    KubernetesAuditParseResult,
};
pub use etcd_bolt::{parse_etcd_bolt_metadata_from_staged_file, EtcdBoltEntry, EtcdBoltSummary};
pub use etcd_wal::{parse_etcd_wal, EtcdWalRecord, EtcdWalSummary};
pub use kubeconfig_parser::{
    parse_kubeconfig, KubeconfigCluster, KubeconfigContext, KubeconfigSummary, KubeconfigUser,
};
pub use kubernetes_analysis::get_source_kubernetes_cluster_summary;
pub use kubernetes_dispatch::{parse_kubernetes_artifact, KubernetesParsedArtifact};
pub use kubernetes_identity::{
    is_identity_clue_candidate, parse_ca_certificate_data_base64,
    parse_certificate_bundle_metadata, parse_certificate_data_base64, parse_certificate_metadata,
    parse_identity_artifact, parse_kubelet_flags, resolve_node_identity, CertificateSummary,
    IdentityArtifactClue, KubeletFlagsSummary, NodeIdentityInputs, ResolvedNodeIdentity,
};
pub use kubernetes_inventory::{
    discover_kubernetes_member_artifacts_for_generation, KubernetesMemberArtifact,
    KubernetesMemberArtifactInventory,
};
pub use kubernetes_parser_error::KubernetesParserError;
pub use kubernetes_read::{read_and_parse, read_identity_clues};
pub use manifest_parser::{
    parse_static_pod_manifests, ManifestContainer, StaticPodManifestSummary,
};
pub use network_parser::{
    parse_cni_config, parse_kubernetes_network_resources, CniNetworkSummary,
    KubernetesEndpointSliceSummary, KubernetesIngressSummary, KubernetesNetworkPolicySummary,
    KubernetesNetworkResource, KubernetesNodeNetworkSummary, KubernetesServiceNetworkSummary,
};

#[derive(Debug, Error)]
pub enum ClusterServiceError {
    #[error("Kubernetes artifact parsing failed: {0}")]
    KubernetesParser(#[from] KubernetesParserError),
    #[error("Kubernetes artifact could not be read: {0}")]
    FileRead(#[from] evidence_access::file_service::FileServiceError),
    #[error("unsupported analysis capability")]
    Unsupported,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("analysis cancelled")]
    Cancelled,
}

impl domain::error::ServiceErrorCategory for ClusterServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::KubernetesParser(error) => error.category(),
            Self::FileRead(error) => error.category(),
            Self::Unsupported => domain::error::ErrorCategory::Unsupported,
            Self::Io(_) | Self::Db(_) => domain::error::ErrorCategory::Io,
            Self::Json(_) => domain::error::ErrorCategory::Internal,
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
        }
    }
}

pub type Result<T> = std::result::Result<T, ClusterServiceError>;

#[cfg(test)]
#[path = "../tests/unit/cluster_service.rs"]
mod tests;
