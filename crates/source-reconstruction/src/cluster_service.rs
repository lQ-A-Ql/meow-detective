use thiserror::Error;

use evidence_access::datasource_service;

mod audit_parser;
mod btrfs_materialization;
mod capability;
mod collection_publication;
pub use collection_publication::validate_collection_publication;
mod etcd_bolt;
mod etcd_wal;
mod events;
mod kubeconfig_parser;
mod kubernetes_analysis;
mod kubernetes_analysis_pages;
mod kubernetes_dispatch;
mod kubernetes_identity;
mod kubernetes_inventory;
mod kubernetes_parser_error;
mod kubernetes_read;
mod kubernetes_yaml;
mod linux_import;
mod lvm_materialization;
mod manifest_parser;
mod manifest_summary;
mod mdraid_materialization;
mod member_binding;
mod network_parser;
mod phase_ledger;
mod publication_guard;
pub use publication_guard::PublicationGuard;
mod resource_projection;
mod topology_projection;

mod kubernetes_paths;

pub use domain::{TopologyEdgeKind, TopologyMemberRole, TopologyScopeKind};
pub use kubernetes_paths::{
    classify_kubernetes_path, discover_kubernetes_artifacts, KubernetesArtifactInventory,
    KubernetesArtifactKind, KubernetesArtifactObservation,
};
pub use topology_projection::{
    observe_source_topology, SourceTopologyFacts, TopologyAssertionRecord,
};

pub use ::ceph_reconstruction::cluster_scope::read_ceph_scope_coverage_report;
pub use ::ceph_reconstruction::cluster_scope::write_ceph_scope_coverage_report;
pub use ::ceph_reconstruction::cluster_scope::CephScopeReportError;
pub use ::evidence_access::storage_pools::discover_linux_evidence_set_mdraid;
pub use ::evidence_access::storage_pools::mdraid_descriptor_path;
pub use ::evidence_access::storage_pools::open_mdraid_reader;
pub use ::evidence_access::storage_pools::open_persisted_mdraid_reader;
pub use ::evidence_access::storage_pools::write_mdraid_descriptor;
pub use ::evidence_access::storage_pools::MdRaidArrayPlan;
pub use ::evidence_access::storage_pools::MdRaidMemberOrigin;
pub use ::evidence_access::storage_pools::MdRaidMemberPlan;
pub use ::evidence_access::storage_pools::MdRaidPlanError;
pub use audit_parser::{
    parse_kubernetes_audit_log, KubernetesAuditEvent, KubernetesAuditIndicator,
    KubernetesAuditParseResult,
};
pub use btrfs_materialization::{materialize_btrfs_pool, materialize_btrfs_pool_with_guard};
pub use capability::{require_ceph_scope, require_kubernetes_scope, require_os_scope};
pub use etcd_bolt::{
    parse_etcd_bolt_metadata, parse_etcd_bolt_metadata_from_staged_file, EtcdBoltEntry,
    EtcdBoltSummary,
};
pub use etcd_wal::{parse_etcd_wal, EtcdWalRecord, EtcdWalSummary};
pub use events::get_linux_evidence_events;
pub use evidence_access::storage_pools::LvmPlanError;
pub use kubeconfig_parser::{
    parse_kubeconfig, KubeconfigCluster, KubeconfigContext, KubeconfigSummary, KubeconfigUser,
};
pub use kubernetes_analysis::get_source_kubernetes_cluster_summary;
pub use kubernetes_dispatch::{
    parse_kubernetes_artifact, parse_kubernetes_artifact_in_workspace, KubernetesParsedArtifact,
};
pub use kubernetes_identity::{
    is_identity_clue_candidate, parse_ca_certificate_data_base64,
    parse_certificate_bundle_metadata, parse_certificate_data_base64, parse_certificate_metadata,
    parse_identity_artifact, parse_kubelet_flags, resolve_node_identity, resolve_node_name,
    CertificateSummary, IdentityArtifactClue, KubeletFlagsSummary, NodeIdentityInputs,
    ResolvedNodeIdentity,
};
pub use kubernetes_inventory::{
    discover_kubernetes_cluster_artifacts, discover_kubernetes_member_artifacts,
    discover_kubernetes_member_artifacts_for_generation, KubernetesClusterArtifactInventory,
    KubernetesMemberArtifact, KubernetesMemberArtifactInventory,
};
pub use kubernetes_parser_error::KubernetesParserError;
pub use kubernetes_read::{read_and_parse, read_identity_clues};
pub use linux_import::{
    plan_linux_evidence_set_import, register_linux_evidence_set_import,
    render_linux_evidence_set_manifest, update_linux_evidence_set_import_state,
    update_linux_evidence_set_manifest_hash, validate_linux_evidence_set_manifest,
    write_linux_evidence_set_manifest, write_linux_evidence_set_manifest_bytes,
    write_linux_evidence_set_manifest_payload, LinuxEvidenceSetImportPlan,
    LinuxEvidenceSetMemberPlan, LinuxEvidenceSetSkippedEntry,
};
pub use lvm_materialization::{
    materialize_lvm_source_catalog, materialize_lvm_source_catalog_with_cancel,
    materialize_lvm_volume, materialize_lvm_volume_with_cancel, materialize_lvm_volume_with_guard,
};
pub use manifest_parser::{
    parse_static_pod_manifests, ManifestContainer, StaticPodManifestSummary,
};
pub use manifest_summary::{read_manifest_summary, LinuxManifestSummary};
pub use mdraid_materialization::{
    materialize_mdraid_array, materialize_mdraid_array_with_cancel,
    materialize_mdraid_array_with_guard, materialize_mdraid_source_catalog,
    materialize_mdraid_source_catalog_with_cancel,
};
pub use member_binding::get_linux_import_member_source_id;
pub use network_parser::{
    parse_cni_config, parse_kubernetes_network_resources, CniNetworkSummary,
    KubernetesEndpointSliceSummary, KubernetesIngressSummary, KubernetesNetworkPolicySummary,
    KubernetesNetworkResource, KubernetesNodeNetworkSummary, KubernetesServiceNetworkSummary,
};
pub use phase_ledger::{record_linux_import_phase, LinuxImportPhaseInput};

#[derive(Debug, Error)]
pub enum ClusterServiceError {
    #[error(transparent)]
    ImportConfig(#[from] evidence_access::datasource_service::ImportSourceConfigError),
    #[error("collection storage plan failed: {0}")]
    CollectionPlan(#[from] datasource_service::CollectionPlanError),
    #[error("Kubernetes artifact parsing failed: {0}")]
    KubernetesParser(#[from] KubernetesParserError),
    #[error("Kubernetes artifact could not be read: {0}")]
    FileRead(#[from] evidence_access::file_service::FileServiceError),
    #[error("cluster parsing is planned but not implemented in this milestone")]
    Unsupported,
    #[error("at least two evidence sources are required for cluster parsing")]
    InsufficientSources,
    #[error("Linux evidence-set import is incomplete")]
    IncompleteImportSet,
    #[error("cluster root must point to a readable directory")]
    InvalidClusterRoot,
    #[error("cluster id is invalid")]
    InvalidClusterId,
    #[error("Linux import member index is out of range")]
    InvalidMemberIndex,
    #[error("linux cluster import did not find supported E01/RAW images in the selected folder")]
    NoSupportedImages,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("data source classification error: {0}")]
    Classification(#[from] datasource_service::DataSourceError),
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("investigation step recording failed: {0}")]
    Step(#[from] source_kernel::storage::StepRecorderError),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("CephFS presence assessment failed: {0}")]
    CephFsPresence(#[from] ceph_reconstruction::ceph_reconstruction::CephFsPresenceError),
    #[error("analysis cancelled")]
    Cancelled,
}

impl domain::error::ServiceErrorCategory for ClusterServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::ImportConfig(error) => error.category(),
            Self::CollectionPlan(error) => error.category(),
            Self::KubernetesParser(error) => error.category(),
            Self::FileRead(error) => error.category(),
            Self::Unsupported => domain::error::ErrorCategory::Unsupported,
            Self::InsufficientSources
            | Self::IncompleteImportSet
            | Self::InvalidClusterRoot
            | Self::InvalidClusterId
            | Self::InvalidMemberIndex
            | Self::NoSupportedImages => domain::error::ErrorCategory::Validation,
            Self::Io(_) | Self::Db(_) => domain::error::ErrorCategory::Io,
            Self::Classification(e) => e.category(),
            Self::Step(error) => error.category(),
            Self::Json(_) => domain::error::ErrorCategory::Internal,
            Self::CephFsPresence(error) => error.category(),
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
        }
    }
}

pub type Result<T> = std::result::Result<T, ClusterServiceError>;

#[cfg(test)]
#[path = "../tests/unit/cluster_service.rs"]
mod tests;
