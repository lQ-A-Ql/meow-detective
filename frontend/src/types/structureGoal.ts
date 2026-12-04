import type { StructureTargetStatus } from './structureRun';

export type StructureGoal =
  | 'inventory'
  | 'namespace_query'
  | 'range_read'
  | 'export'
  | 'analyze'
  | 'event_query'
  | 'historical_query'
  | 'deep_verify'
  | 'runtime_inspection';

export type StructureAnalysisProfile =
  | 'native-import'
  | 'native-artifacts'
  | 'native-timeline'
  | 'ceph-osd-metadata'
  | 'cephfs-namespace'
  | 'kubernetes-metadata'
  | 'guest-linux-artifacts';

export interface StructureGoalMetadata {
  consumerId: string;
  goal: StructureGoal;
  profileId?: StructureAnalysisProfile;
  status: StructureTargetStatus;
  errorJson?: string;
  diagnostic?: StructureGoalDiagnostic;
}

export interface StructureGoalSupport {
  consumerId: string;
  goal: StructureGoal;
  profileId?: StructureAnalysisProfile;
  workKey: string;
  evidenceId?: string;
}

export interface StructureGoalResult extends StructureGoalMetadata {
  workKeys: string[];
  evidenceIds: string[];
}

export interface StructureGoalResultRecordedEvent {
  kind: 'goal_result_recorded';
  result: StructureGoalMetadata;
}

export interface StructureGoalSupportRecordedEvent {
  kind: 'goal_support_recorded';
  support: StructureGoalSupport;
}

export type StructureGoalEventPayload = StructureGoalResultRecordedEvent | StructureGoalSupportRecordedEvent;

export type StructureGoalFailure =
  | { kind: 'missing_producer'; producerId: string }
  | { kind: 'unsupported_platform'; platform: 'windows' | 'linux' | 'android' | 'unknown' }
  | { kind: 'unsupported_scope' }
  | { kind: 'unsupported_goal' }
  | { kind: 'incomplete_output' }
  | { kind: 'target'; failure: StructureGoalTargetFailure };

export type StructureGoalCapability =
  | 'acquired_bytes'
  | 'container_metadata'
  | 'member_metadata'
  | 'block_range'
  | 'device_set'
  | 'committed_tree'
  | 'namespace'
  | 'file_range'
  | 'object_inventory'
  | 'object_range'
  | 'kv_inventory'
  | 'key_range'
  | 'log_frames'
  | 'event_range'
  | 'resource_records'
  | 'runtime_state';

export type StructureGoalTargetFailure =
  | { kind: 'missing_capabilities'; capabilities: StructureGoalCapability[] }
  | {
      kind: 'missing_evidence';
      requirement:
        | 'member'
        | 'backing_version'
        | 'native_version_witness'
        | 'namespace_page'
        | 'referenced_content'
        | 'runtime_snapshot'
        | 'decryption_material';
    }
  | { kind: 'unsupported_feature'; capability: StructureGoalCapability }
  | {
      kind: 'corrupt_metadata';
      reason:
        'invalid_structure' | 'invalid_checksum' | 'truncated' | 'invalid_native_order' | 'inconsistent_references';
    }
  | {
      kind: 'conflicted';
      reason: 'member_identity' | 'native_version' | 'input_changed' | 'publication_owner';
    }
  | { kind: 'cancelled'; scope: 'target' | 'run' | 'source' | 'case' }
  | {
      kind: 'resource_limit';
      resource:
        | 'bytes'
        | 'metadata'
        | 'readers'
        | 'handles'
        | 'workers'
        | 'cpu'
        | 'catalogs'
        | 'io_domains'
        | 'active_work'
        | 'dependency_depth'
        | 'mapping_nodes'
        | 'read_operations'
        | 'dependency_edges';
      required: number;
      limit: number;
    }
  | { kind: 'io_unavailable' }
  | { kind: 'deadline_exceeded' }
  | { kind: 'required_dependency_failed' };

export type StructureGoalProducer =
  | 'native-processing/process-graph'
  | 'native-processing/process-platform'
  | 'native-processing/process-artifacts'
  | 'native-processing/process-search'
  | 'native-processing/process-timeline'
  | 'native-processing/process-android'
  | 'ceph-osd-metadata'
  | 'cephfs-namespace'
  | 'kubernetes-metadata'
  | 'guest-linux-artifacts'
  | 'ceph-osd-metadata/analyze-published-native-state'
  | 'cephfs-namespace/analyze-published-native-state'
  | 'kubernetes-metadata/analyze-published-native-state'
  | 'guest-linux-artifacts/analyze-published-native-state';

export type StructureGoalTargetDiagnostic =
  | Exclude<StructureGoalTargetFailure, { kind: 'resource_limit' }>
  | {
      kind: 'resource_limit';
      resource: Extract<StructureGoalTargetFailure, { kind: 'resource_limit' }>['resource'];
      required: string;
      limit: string;
    };

export type StructureGoalDiagnostic =
  | { kind: 'missing_producer'; producerId: StructureGoalProducer }
  | { kind: 'unsupported_platform'; platform: 'windows' | 'linux' | 'android' | 'unknown' }
  | { kind: 'unsupported_scope' }
  | { kind: 'unsupported_goal' }
  | { kind: 'incomplete_output' }
  | { kind: 'target'; failure: StructureGoalTargetDiagnostic };

export interface StructureGoalReport {
  schema: 'structure-goal-results-v1';
  results: Array<
    Omit<StructureGoalResult, 'errorJson' | 'diagnostic'> & {
      error?: StructureGoalFailure;
    }
  >;
}

/** Preserve the native u64 JSON text; numeric decoding requires a lossless JSON decoder. */
export type StructureGoalReportJson = string;
