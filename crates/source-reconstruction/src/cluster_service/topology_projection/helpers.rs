use persistence_sqlite::repositories::LinuxTopologyEdgeRecord;
use persistence_sqlite::repositories::LinuxTopologyMembershipRecord;
use persistence_sqlite::repositories::LinuxTopologyScopeRecord;

use crate::cluster_service::{TopologyEdgeKind, TopologyMemberRole, TopologyScopeKind};

pub(super) fn system_root(path: &str) -> &str {
    match infrastructure::paths::strip_partition_marker_prefix(path) {
        Some(relative) => path[..path.len() - relative.len()].trim_matches(['/', '\\']),
        None => "",
    }
}

pub(super) fn source_storage(
    scope: &str,
    source: &str,
) -> domain::investigation::RelationObservation {
    domain::investigation::RelationObservation {
        source_id: scope.into(),
        target_id: source.into(),
        role: "observed_on".into(),
        source_label: scope.into(),
        target_label: source.into(),
        confidence: "proven".into(),
        file_id: None,
        version: None,
        observed_at: None,
        storage: Some(domain::investigation::StorageReference::PublishedSource {
            id: source.into(),
        }),
    }
}

pub(super) fn scope_record(
    id: &str,
    case_id: &str,
    kind: TopologyScopeKind,
    name: String,
    completeness: &str,
) -> LinuxTopologyScopeRecord {
    LinuxTopologyScopeRecord {
        id: id.to_string(),
        case_id: case_id.to_string(),
        scope_kind: kind.as_str().to_string(),
        name,
        identity_state: match kind {
            TopologyScopeKind::PhysicalHost => "unproven",
            _ => "candidate",
        }
        .to_string(),
        identity_fingerprint: None,
        status: scope_status(completeness).to_string(),
        evidence_completeness: completeness.to_string(),
        diagnostics_json: "[]".to_string(),
    }
}

fn scope_status(completeness: &str) -> &'static str {
    match completeness {
        "complete" => "ready",
        "partial" => "partial",
        _ => "discovered",
    }
}

pub(super) fn membership_record(
    scope_id: &str,
    data_source_id: &str,
    role: TopologyMemberRole,
    basis: &str,
) -> LinuxTopologyMembershipRecord {
    LinuxTopologyMembershipRecord {
        scope_id: scope_id.to_string(),
        data_source_id: data_source_id.to_string(),
        role: role.as_str().to_string(),
        member_index: None,
        confidence: "candidate".to_string(),
        provenance_json: serde_json::json!({ "basis": basis }).to_string(),
    }
}

pub(super) fn edge_record(
    source_scope_id: &str,
    target_scope_id: &str,
    edge_kind: TopologyEdgeKind,
    basis: &str,
) -> LinuxTopologyEdgeRecord {
    LinuxTopologyEdgeRecord {
        source_scope_id: source_scope_id.to_string(),
        target_scope_id: target_scope_id.to_string(),
        edge_kind: edge_kind.as_str().to_string(),
        confidence: "candidate".to_string(),
        provenance_json: serde_json::json!({ "basis": basis }).to_string(),
    }
}

pub(super) fn is_pve_path(path: &str) -> bool {
    let path = infrastructure::paths::strip_partition_marker_prefix(path).unwrap_or(path);
    let path = normalized_path(path);
    path.starts_with("/etc/pve/") || path == "/etc/pve" || path == "/etc/corosync/corosync.conf"
}

pub(super) fn pve_qemu_vm_id(path: &str) -> Option<String> {
    let normalized = normalized_path(path);
    let (_, path) = normalized.rsplit_once("/etc/pve/")?;
    let file_name = match path.strip_prefix("nodes/") {
        Some(node) => node.split_once('/')?.1,
        None => path,
    }
    .strip_prefix("qemu-server/")?;
    let vm_id = file_name.strip_suffix(".conf")?;
    (!vm_id.is_empty() && vm_id.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| vm_id.to_string())
}

pub(super) fn normalized_path(path: &str) -> String {
    let path = path.replace('\\', "/").to_ascii_lowercase();
    if path.starts_with('/') {
        path
    } else {
        format!("/{path}")
    }
}
