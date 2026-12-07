import type { GoalFailure, TargetFailure } from '@/gen/proto/meow/structure/failure/v1/failure_pb';
import type { CapabilityKind } from '@/gen/proto/meow/structure/primitives/v1/primitives_pb';

const capabilities = [
  'unspecified',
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
] as const;

function capability(value: CapabilityKind) {
  const name = capabilities[value];
  if (!name || name === 'unspecified') throw new Error('Unknown capability');
  return name;
}

export function targetFailure(value: TargetFailure) {
  const failure = value.failure;
  switch (failure.case) {
    case 'missingCapabilities':
      return { kind: 'missing_capabilities' as const, capabilities: failure.value.capabilities.map(capability) };
    case 'missingEvidence':
      return { kind: 'missing_evidence' as const, requirement: failure.value };
    case 'unsupportedFeature':
      return { kind: 'unsupported_feature' as const, capability: capability(failure.value) };
    case 'corruptMetadata':
      return { kind: 'corrupt_metadata' as const, reason: failure.value };
    case 'conflicted':
      return { kind: 'conflicted' as const, reason: failure.value };
    case 'cancelled':
      return { kind: 'cancelled' as const, scope: failure.value };
    case 'resourceLimit':
      return {
        kind: 'resource_limit' as const,
        resource: failure.value.resource,
        required: failure.value.required,
        limit: failure.value.limit,
      };
    case 'ioUnavailable':
      return { kind: 'io_unavailable' as const };
    case 'deadlineExceeded':
      return { kind: 'deadline_exceeded' as const };
    case 'requiredDependencyFailed':
      return { kind: 'required_dependency_failed' as const };
    default:
      throw new Error('Missing target failure');
  }
}

export function goalFailure(value: GoalFailure) {
  const failure = value.failure;
  switch (failure.case) {
    case 'missingProducer':
      return { kind: 'missing_producer' as const, producerId: failure.value };
    case 'unsupportedPlatform':
      return { kind: 'unsupported_platform' as const, platform: failure.value };
    case 'unsupportedScope':
      return { kind: 'unsupported_scope' as const };
    case 'unsupportedGoal':
      return { kind: 'unsupported_goal' as const };
    case 'incompleteOutput':
      return { kind: 'incomplete_output' as const };
    case 'target':
      return { kind: 'target' as const, failure: targetFailure(failure.value) };
    default:
      throw new Error('Missing goal failure');
  }
}
