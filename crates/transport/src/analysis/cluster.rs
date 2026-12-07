use super::{model, wire, CommandError};

message!(LinuxEvidenceSetListItemDto => LinuxEvidenceSetListItem {
    import_set_id: direct, name: direct, state: direct, member_count: direct, ready_count: direct, failed_count: direct,
});
message!(LinuxEvidenceSetSummaryDto => LinuxEvidenceSetSummary {
    import_set_id: direct, name: direct, state: direct, member_count: direct, ready_count: direct,
    failed_count: direct, capability_level: direct, manifest_digest: direct, manifest_schema_version: direct,
    collected_at: optional_time, members: list, scopes: list, edges: list, derived_sources: list,
    mdraid_arrays: list, diagnostics: direct,
});
message!(LinuxMdRaidArrayDto => LinuxMdRaidArray {
    array_uuid: direct, name: direct, level: direct, layout: direct, chunk_sectors: direct,
    raid_disks: direct, min_data_size_sectors: direct, capacity_mismatch: direct, filesystem: direct, members: list,
});
message!(LinuxMdRaidMemberDto => LinuxMdRaidMember {
    dev_number: direct, vg_name: direct, lv_name: direct, data_offset_sectors: direct, data_size_sectors: direct, super_offset_sectors: direct,
});
message!(LinuxEvidenceSetMemberSummaryDto => LinuxEvidenceSetMemberSummary {
    member_index: direct, data_source_id: direct, source_name: direct, source_path: direct,
    source_kind: direct, import_state: direct, hash_status: direct, provenance_status: direct,
    hostname: direct, operating_system: direct, os_version: direct, kernel_version: direct,
    addresses: direct, roles: direct, services: direct, containers: direct, diagnostics: direct,
});
message!(LinuxTopologyScopeSummaryDto => LinuxTopologyScopeSummary {
    id: direct, kind: direct, name: direct, identity_state: direct, status: direct,
    evidence_completeness: direct, member_count: direct, member_source_ids: direct, member_roles: list, diagnostics: direct,
});
message!(LinuxTopologyMemberSummaryDto => LinuxTopologyMemberSummary {
    data_source_id: direct, role: direct, member_index: direct, confidence: direct,
});
message!(LinuxTopologyEdgeSummaryDto => LinuxTopologyEdgeSummary {
    source_scope_id: direct, target_scope_id: direct, kind: direct, confidence: direct, provenance: direct,
});
message!(LinuxDerivedSourceSummaryDto => LinuxDerivedSourceSummary {
    data_source_id: direct, kind: direct, import_state: direct, provenance_status: direct, source_path: direct,
});
message!(KubernetesClusterSummaryDto => KubernetesClusterSummary {
    status: status, scope_id: direct, scope_name: direct, selected_data_source_id: direct, expected_member_count: direct,
    ready_member_count: direct, control_plane_member_count: direct, artifact_count: direct, nodes: list, artifacts: list, diagnostics: direct,
});
message!(KubernetesClusterNodeDto => KubernetesClusterNode {
    data_source_id: direct, source_name: direct, node_name: direct, control_plane: direct,
    artifact_count: direct, parsed_artifact_count: direct, failed_artifact_count: direct, status: status, diagnostics: direct,
});
message!(KubernetesClusterArtifactDto => KubernetesClusterArtifact {
    data_source_id: direct, file_id: direct, path: direct, kind: direct, size: direct, deleted: direct,
    encrypted: direct, status: status, detail: direct, diagnostics: direct,
});
collection!(LinuxEvidenceSetListItemDto => LinuxEvidenceSets);
