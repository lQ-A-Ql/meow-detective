use std::collections::BTreeMap;

use domain::{structure::SourceCaptureRef, FileEntry};
use persistence_source::repositories::ceph_osd_repo::CephOsdInventoryRecord;
use persistence_sqlite::repositories::{
    linux_topology_artifact_repo::LinuxTopologyArtifactRecord,
    linux_topology_edge_repo::LinuxTopologyEdgeRecord,
    linux_topology_membership_repo::LinuxTopologyMembershipRecord,
    linux_topology_scope_repo::LinuxTopologyScopeRecord,
    provenance_assertion_repo::ProvenanceAssertionRecord, storage_object_repo::StorageObjectRecord,
};
use serde::{Deserialize, Serialize};

/// Serializable observations belonging exclusively to one source capture.
///
/// Scope IDs retain the projection namespace. File-backed candidates reference
/// their catalog records through `scope_file_basis`; host/OS candidates use the
/// source catalog, and Ceph candidates use the native `ceph_osds` inventory.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceTopologyFacts {
    pub capture: SourceCaptureRef,
    pub projection_id: String,
    pub member_index: u32,
    pub scopes: Vec<LinuxTopologyScopeRecord>,
    pub memberships: Vec<LinuxTopologyMembershipRecord>,
    pub edges: Vec<LinuxTopologyEdgeRecord>,
    pub artifacts: Vec<LinuxTopologyArtifactRecord>,
    pub storage_objects: Vec<StorageObjectRecord>,
    pub assertions: Vec<ProvenanceAssertionRecord>,
    pub scope_file_basis: BTreeMap<String, Vec<FileEntry>>,
    pub ceph_osds: Vec<CephOsdInventoryRecord>,
}

impl SourceTopologyFacts {
    pub(super) fn new(capture: SourceCaptureRef, projection_id: &str, member_index: u32) -> Self {
        Self {
            capture,
            projection_id: projection_id.to_string(),
            member_index,
            scopes: Vec::new(),
            memberships: Vec::new(),
            edges: Vec::new(),
            artifacts: Vec::new(),
            storage_objects: Vec::new(),
            assertions: Vec::new(),
            scope_file_basis: BTreeMap::new(),
            ceph_osds: Vec::new(),
        }
    }
}
