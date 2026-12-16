import type { RunReference, RunState, ActivityState, TargetStatus } from '@/gen/proto/meow/structure/v1/run_pb';
import type { RunRecoveryFailure, RunSummary } from '@/gen/proto/meow/structure/query/v1/query_pb';
import type { Goal } from '@/gen/proto/meow/structure/primitives/v1/primitives_pb';

const runStates = [
  'unspecified',
  'queued',
  'running',
  'succeeded',
  'partial',
  'failed',
  'cancelled',
  'interrupted',
] as const;
const activityStates = [
  'unspecified',
  'pending',
  'ready',
  'admitted',
  'running',
  'succeeded',
  'failed',
  'blocked',
  'cancelled',
] as const;
const targetStatuses = [
  'unspecified',
  'verified',
  'partial',
  'needs_evidence',
  'unsupported_feature',
  'corrupt_metadata',
  'conflicted',
  'failed',
  'cancelled',
] as const;
const goals = [
  'unspecified',
  'inventory',
  'namespace_query',
  'range_read',
  'export',
  'analyze',
  'event_query',
  'historical_query',
  'deep_verify',
  'runtime_inspection',
] as const;

export function runState(value: RunState) {
  const state = runStates[value];
  if (!state || state === 'unspecified') throw new Error('Unknown structure run state');
  return state;
}

export function activityState(value: ActivityState) {
  const state = activityStates[value];
  if (!state || state === 'unspecified') throw new Error('Unknown activity state');
  return state;
}

export function targetStatus(value: TargetStatus) {
  const state = targetStatuses[value];
  if (!state || state === 'unspecified') throw new Error('Unknown target status');
  return state;
}

export function goalName(value: Goal) {
  const goal = goals[value];
  if (!goal || goal === 'unspecified') throw new Error('Unknown structure goal');
  return goal;
}

export function runReference(
  value: RunReference,
): Omit<RunReference, '$typeName' | 'state'> & { state: ReturnType<typeof runState> } {
  if (!value.caseId || !value.runId || !value.attemptId) throw new Error('Incomplete run reference');
  return { ...value, state: runState(value.state) };
}

export function recoveryFailure(value: RunRecoveryFailure | undefined) {
  if (!value) return undefined;
  if (value.stage !== 'preparation' && value.stage !== 'publication') {
    throw new Error('Unknown run recovery stage');
  }
  if (!value.code || !value.message) throw new Error('Incomplete run recovery failure');
  return {
    stage: value.stage,
    code: value.code,
    message: value.message,
    retryable: value.retryable,
  };
}

export function summary(value: RunSummary) {
  if (!value.reference) throw new Error('Missing run reference');
  return { ...value, ...runReference(value.reference), recoveryFailure: recoveryFailure(value.recoveryFailure) };
}
