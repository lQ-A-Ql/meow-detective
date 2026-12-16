export type ImportPhase =
  | 'queued'
  | 'attach'
  | 'probe'
  | 'enumerate'
  | 'mergeEnumeration'
  | 'analyze'
  | 'mergeAnalysis'
  | 'hashEvidence'
  | 'buildIndexes'
  | 'timeline'
  | 'checkpoint'
  | 'postReady'
  | 'finalize';

export type ImportPhaseState =
  'pending' | 'running' | 'completed' | 'skipped' | 'cancelling' | 'cancelled' | 'failed' | 'partial';

export type ImportPhaseMetrics = Omit<ProtoMetrics, '$typeName'>;

export type ImportPhaseProgress = Omit<ProtoPhase, '$typeName' | 'phase' | 'state' | 'metrics' | 'partialResults'> & {
  phase: ImportPhase;
  state: ImportPhaseState;
  metrics: ImportPhaseMetrics;
  partialResults: PartialResult[];
};

export type PartialResultKind =
  | 'fileTree'
  | 'fileRows'
  | 'partition'
  | 'timelineEvents'
  | 'timelineBuckets'
  | 'artifactFamily'
  | 'searchIndex'
  | 'evidenceHash';

export type ResultFreshness = 'ready' | 'partial' | 'deferred' | 'stale' | 'invalidated';

export type PartialResult = Omit<ProtoPartial, '$typeName' | 'kind' | 'freshness'> & {
  kind: PartialResultKind;
  freshness: ResultFreshness;
};

export type CancelReason = 'userRequested' | 'caseClosing' | 'memoryLimit' | 'superseded';

export type CancellationState = 'notRequested' | 'requested' | 'acknowledged' | 'draining' | 'cancelled' | 'timedOut';

export type JobCancellation = Omit<ProtoCancellation, '$typeName' | 'state'> & {
  state: CancellationState;
};

export type IndexCacheStatus = Omit<ProtoCache, '$typeName'>;

export type PerformanceReportSummary = Omit<ProtoPerformanceSummary, '$typeName'>;

export type PerformanceMetric = Omit<ProtoMetric, '$typeName'>;

export type PerformanceReport = Omit<ProtoPerformance, '$typeName' | 'summary' | 'metrics'> & {
  summary: PerformanceReportSummary;
  metrics: PerformanceMetric[];
};

export interface WarningItem {
  id: string;
  title: string;
  detail: string;
}

export interface TraceItem {
  id: string;
  ts: string;
  message: string;
}
import type {
  ImportPhaseMetrics as ProtoMetrics,
  ImportPhaseProgress as ProtoPhase,
  PartialResult as ProtoPartial,
  JobCancellation as ProtoCancellation,
  IndexCacheStatus as ProtoCache,
  PerformanceReportSummary as ProtoPerformanceSummary,
  PerformanceMetric as ProtoMetric,
  PerformanceReport as ProtoPerformance,
} from '@/gen/proto/meow/events/imports/v1/import_pb';

export type ImportAcceptance = ReturnType<typeof import('@/lib/api/import-codec').importAcceptance>;
