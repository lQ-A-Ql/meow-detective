import type { TFunction } from 'i18next';
import type { StructureGoalDiagnostic, StructureGoalTargetDiagnostic } from '@/types/structureGoal';
import { GoalEventPageError } from './goal-event-page';

const vocabulary = {
  producers: [
    'native-processing/process-graph',
    'native-processing/process-platform',
    'native-processing/process-artifacts',
    'native-processing/process-search',
    'native-processing/process-timeline',
    'native-processing/process-android',
    'ceph-osd-metadata',
    'cephfs-namespace',
    'kubernetes-metadata',
    'guest-linux-artifacts',
    'ceph-osd-metadata/analyze-published-native-state',
    'cephfs-namespace/analyze-published-native-state',
    'kubernetes-metadata/analyze-published-native-state',
    'guest-linux-artifacts/analyze-published-native-state',
  ],
  platforms: ['windows', 'linux', 'android', 'unknown'],
  capabilities: [
    'acquired_bytes',
    'container_metadata',
    'member_metadata',
    'block_range',
    'device_set',
    'committed_tree',
    'namespace',
    'file_range',
    'object_inventory',
    'object_range',
    'kv_inventory',
    'key_range',
    'log_frames',
    'event_range',
    'resource_records',
    'runtime_state',
  ],
  requirements: [
    'member',
    'backing_version',
    'native_version_witness',
    'namespace_page',
    'referenced_content',
    'runtime_snapshot',
    'decryption_material',
  ],
  metadataReasons: [
    'invalid_structure',
    'invalid_checksum',
    'truncated',
    'invalid_native_order',
    'inconsistent_references',
  ],
  conflictReasons: ['member_identity', 'native_version', 'input_changed', 'publication_owner'],
  scopes: ['target', 'run', 'source', 'case'],
  resources: [
    'bytes',
    'metadata',
    'readers',
    'handles',
    'workers',
    'cpu',
    'catalogs',
    'io_domains',
    'active_work',
    'dependency_depth',
    'mapping_nodes',
    'read_operations',
    'dependency_edges',
  ],
} satisfies Record<string, readonly string[]>;

function name(group: keyof typeof vocabulary, value: string, t: TFunction): string {
  if (!vocabulary[group].includes(value)) throw new GoalEventPageError('invalid_page');
  return t(`structureRun.diagnostics.${group}.${value}`);
}

function decimal(value: string): string {
  if (value.length === 0 || value.length > 20) throw new GoalEventPageError('invalid_page');
  const number = BigInt(value);
  if (number < 0n || number > 18446744073709551615n || number.toString() !== value) {
    throw new GoalEventPageError('invalid_page');
  }
  return value;
}

export function goalDiagnosticText(diagnostic: StructureGoalDiagnostic, t: TFunction): string {
  switch (diagnostic.kind) {
    case 'missing_producer':
      return t('structureRun.diagnostics.missingProducer', { producer: name('producers', diagnostic.producerId, t) });
    case 'unsupported_platform':
      return t('structureRun.diagnostics.unsupportedPlatform', { platform: name('platforms', diagnostic.platform, t) });
    case 'unsupported_scope':
      return t('structureRun.diagnostics.unsupportedScope');
    case 'unsupported_goal':
      return t('structureRun.diagnostics.unsupportedGoal');
    case 'incomplete_output':
      return t('structureRun.diagnostics.incompleteOutput');
    case 'target':
      return targetDiagnosticText(diagnostic.failure, t);
    default:
      throw new GoalEventPageError('invalid_page');
  }
}

function targetDiagnosticText(failure: StructureGoalTargetDiagnostic, t: TFunction): string {
  switch (failure.kind) {
    case 'missing_capabilities':
      return t('structureRun.diagnostics.missingCapabilities', {
        capabilities: failure.capabilities
          .map((value) => name('capabilities', value, t))
          .join(t('structureRun.diagnostics.separator')),
      });
    case 'missing_evidence':
      return t('structureRun.diagnostics.missingEvidence', {
        requirement: name('requirements', failure.requirement, t),
      });
    case 'unsupported_feature':
      return t('structureRun.diagnostics.unsupportedFeature', {
        capability: name('capabilities', failure.capability, t),
      });
    case 'corrupt_metadata':
      return t('structureRun.diagnostics.corruptMetadata', { reason: name('metadataReasons', failure.reason, t) });
    case 'conflicted':
      return t('structureRun.diagnostics.conflicted', { reason: name('conflictReasons', failure.reason, t) });
    case 'cancelled':
      return t('structureRun.diagnostics.cancelled', { scope: name('scopes', failure.scope, t) });
    case 'resource_limit':
      return t('structureRun.diagnostics.resourceLimit', {
        resource: name('resources', failure.resource, t),
        required: decimal(failure.required),
        limit: decimal(failure.limit),
      });
    case 'io_unavailable':
      return t('structureRun.diagnostics.ioUnavailable');
    case 'deadline_exceeded':
      return t('structureRun.diagnostics.deadlineExceeded');
    case 'required_dependency_failed':
      return t('structureRun.diagnostics.requiredDependencyFailed');
    default:
      throw new GoalEventPageError('invalid_page');
  }
}
