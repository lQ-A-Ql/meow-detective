use std::collections::BTreeMap;

use domain::{structure::SourceCaptureRef, FileEntry};
use persistence_source::repositories::CephOsdInventoryRecord;
use persistence_sqlite::repositories::LinuxTopologyArtifactRecord;
use persistence_sqlite::repositories::LinuxTopologyEdgeRecord;
use persistence_sqlite::repositories::LinuxTopologyMembershipRecord;
use persistence_sqlite::repositories::LinuxTopologyScopeRecord;
use persistence_sqlite::repositories::StorageObjectRecord;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyAssertionRecord {
    pub id: String,
    pub case_id: String,
    pub subject_domain: String,
    pub subject_id: String,
    pub relation_kind: String,
    pub source_data_source_id: Option<String>,
    pub source_file_id: Option<String>,
    pub confidence: String,
    pub basis: String,
    pub parser: String,
    pub parser_version: String,
    pub content_digest: Option<String>,
    pub details_json: String,
}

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
    pub assertions: Vec<TopologyAssertionRecord>,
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
