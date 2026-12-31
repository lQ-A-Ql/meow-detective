use super::{model, wire, CommandError};

message!(ImportBatchListItemDto => ImportBatchListItem {
    batch_id: direct, name: direct, state: direct, member_count: direct, ready_count: direct, failed_count: direct,
});
message!(ImportBatchSummaryDto => ImportBatchSummary {
    batch_id: direct, capability_level: direct, manifest_digest: direct, source_ids: direct, diagnostics: direct,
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
message!(ExternalEvidenceSetSummary => ExternalEvidenceSetSummary {
    case_id: direct, set_id: direct, provider: label, kind: label, state: direct,
    manifest_blake3: direct, member_count: direct, created_at: direct,
});
collection!(ImportBatchListItemDto => ImportBatches);
collection!(ExternalEvidenceSetSummary => ExternalEvidenceSets);
