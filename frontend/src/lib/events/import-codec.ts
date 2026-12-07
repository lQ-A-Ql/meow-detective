import {
  CancellationState,
  ImportPhase,
  ImportPhaseState,
  PartialResultKind,
  ResultFreshness,
  type ImportPhaseProgress as WirePhase,
  type JobCancellation as WireCancellation,
  type PartialResult as WirePartial,
  type PerformanceReport as WirePerformance,
} from '@/gen/proto/meow/events/imports/v1/import_pb';
import type { ImportPhaseProgress, JobCancellation, PartialResult, PerformanceReport } from '@/types/import';

const phases = {
  [ImportPhase.QUEUED]: 'queued',
  [ImportPhase.ATTACH]: 'attach',
  [ImportPhase.PROBE]: 'probe',
  [ImportPhase.ENUMERATE]: 'enumerate',
  [ImportPhase.MERGE_ENUMERATION]: 'mergeEnumeration',
  [ImportPhase.ANALYZE]: 'analyze',
  [ImportPhase.MERGE_ANALYSIS]: 'mergeAnalysis',
  [ImportPhase.HASH_EVIDENCE]: 'hashEvidence',
  [ImportPhase.BUILD_INDEXES]: 'buildIndexes',
  [ImportPhase.TIMELINE]: 'timeline',
  [ImportPhase.CHECKPOINT]: 'checkpoint',
  [ImportPhase.POST_READY]: 'postReady',
  [ImportPhase.FINALIZE]: 'finalize',
} as const satisfies Record<Exclude<ImportPhase, ImportPhase.UNSPECIFIED>, ImportPhaseProgress['phase']>;

const states = {
  [ImportPhaseState.PENDING]: 'pending',
  [ImportPhaseState.RUNNING]: 'running',
  [ImportPhaseState.COMPLETED]: 'completed',
  [ImportPhaseState.SKIPPED]: 'skipped',
  [ImportPhaseState.CANCELLING]: 'cancelling',
  [ImportPhaseState.CANCELLED]: 'cancelled',
  [ImportPhaseState.FAILED]: 'failed',
  [ImportPhaseState.PARTIAL]: 'partial',
} as const satisfies Record<Exclude<ImportPhaseState, ImportPhaseState.UNSPECIFIED>, ImportPhaseProgress['state']>;

const kinds = {
  [PartialResultKind.FILE_TREE]: 'fileTree',
  [PartialResultKind.FILE_ROWS]: 'fileRows',
  [PartialResultKind.PARTITION]: 'partition',
  [PartialResultKind.TIMELINE_EVENTS]: 'timelineEvents',
  [PartialResultKind.TIMELINE_BUCKETS]: 'timelineBuckets',
  [PartialResultKind.ARTIFACT_FAMILY]: 'artifactFamily',
  [PartialResultKind.SEARCH_INDEX]: 'searchIndex',
  [PartialResultKind.EVIDENCE_HASH]: 'evidenceHash',
} as const satisfies Record<Exclude<PartialResultKind, PartialResultKind.UNSPECIFIED>, PartialResult['kind']>;

const freshness = {
  [ResultFreshness.READY]: 'ready',
  [ResultFreshness.PARTIAL]: 'partial',
  [ResultFreshness.DEFERRED]: 'deferred',
  [ResultFreshness.STALE]: 'stale',
  [ResultFreshness.INVALIDATED]: 'invalidated',
} as const satisfies Record<Exclude<ResultFreshness, ResultFreshness.UNSPECIFIED>, PartialResult['freshness']>;

const cancellations = {
  [CancellationState.NOT_REQUESTED]: 'notRequested',
  [CancellationState.REQUESTED]: 'requested',
  [CancellationState.ACKNOWLEDGED]: 'acknowledged',
  [CancellationState.DRAINING]: 'draining',
  [CancellationState.CANCELLED]: 'cancelled',
  [CancellationState.TIMED_OUT]: 'timedOut',
} as const satisfies Record<Exclude<CancellationState, CancellationState.UNSPECIFIED>, JobCancellation['state']>;

export function eventLabel<Value extends string>(code: number, labels: Partial<Record<number, Value>>): Value {
  const value = labels[code];
  if (value === undefined) throw new Error('Application event enum is invalid');
  return value;
}

export function importPhase(value: WirePhase): ImportPhaseProgress {
  if (!value.metrics) throw new Error('Import phase metrics are required');
  return {
    ...value,
    phase: eventLabel(value.phase, phases),
    state: eventLabel(value.state, states),
    metrics: value.metrics,
    partialResults: value.partialResults.map(partialResult),
  };
}

export function partialResult(value: WirePartial): PartialResult {
  return {
    ...value,
    kind: eventLabel(value.kind, kinds),
    freshness: eventLabel(value.freshness, freshness),
  };
}

export function jobCancellation(value: WireCancellation): JobCancellation {
  return { ...value, state: eventLabel(value.state, cancellations) };
}

export function performanceReport(value: WirePerformance): PerformanceReport {
  if (!value.summary) throw new Error('Performance report summary is required');
  return { ...value, summary: value.summary };
}
