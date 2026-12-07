import type { EventFrame } from '@/gen/proto/meow/events/v1/events_pb';
import type {
  JobMessage,
  JobProgress,
  PartitionProgress,
  StructureRunChanged,
} from '@/gen/proto/meow/events/lifecycle/v1/lifecycle_pb';
import type { EventEnvelope } from '@/types/events';
import { analysisProgress, fileProgress } from './analysis-codec';
import { importPhase, jobCancellation, partialResult, performanceReport } from './import-codec';

function jobPayload<Value extends JobMessage | JobProgress | PartitionProgress>(value: Value): Value {
  if (!value.caseId.trim() || !value.jobId.trim()) throw new Error('Job event identity is required');
  return value;
}

export function structureSignal(value: StructureRunChanged) {
  const { scope } = value;
  if (!scope.case) throw new Error('Structure run event scope is required');
  return {
    ...value,
    scope:
      scope.case === 'run'
        ? { kind: 'run' as const }
        : scope.case === 'target'
          ? { kind: 'target' as const, targetId: scope.value.targetId }
          : {
              kind: 'activity' as const,
              workKey: scope.value.workKey,
              subjectId: scope.value.subjectId,
              targetId: scope.value.targetId,
            },
  };
}

export function applicationEvent(frame: EventFrame): EventEnvelope {
  const envelope = { eventId: frame.eventId, ts: frame.timestamp };
  const payload = frame.payload;
  switch (payload.case) {
    case 'caseOpened':
      return { ...envelope, topic: 'case-opened', payload: payload.value };
    case 'caseClosed':
      return { ...envelope, topic: 'case-closed', payload: payload.value };
    case 'jobCreated':
      return {
        ...envelope,
        topic: 'job-created',
        payload: { ...jobPayload(payload.value), name: payload.value.detail },
      };
    case 'jobStarted':
      return { ...envelope, topic: 'job-started', payload: jobPayload(payload.value) };
    case 'jobProgress':
      return { ...envelope, topic: 'job-progress', payload: jobPayload(payload.value) };
    case 'jobCompleted':
      return {
        ...envelope,
        topic: 'job-completed',
        payload: { ...jobPayload(payload.value), message: payload.value.detail },
      };
    case 'jobFailed':
      return {
        ...envelope,
        topic: 'job-failed',
        payload: { ...jobPayload(payload.value), error: payload.value.detail },
      };
    case 'jobCancelled':
      return {
        ...envelope,
        topic: 'job-cancelled',
        payload: { ...jobPayload(payload.value), reason: payload.value.detail },
      };
    case 'dataSourceImported':
      return { ...envelope, topic: 'data-source-imported', payload: payload.value };
    case 'artifactAdded':
      return { ...envelope, topic: 'artifact-added', payload: payload.value };
    case 'timelineUpdated':
      return { ...envelope, topic: 'timeline-updated', payload: payload.value };
    case 'searchIndexProgress':
      return { ...envelope, topic: 'search-index-progress', payload: payload.value };
    case 'partitionProgress':
      return { ...envelope, topic: 'partition-progress', payload: jobPayload(payload.value) };
    case 'importPhaseProgress':
      return { ...envelope, topic: 'import-phase-progress', payload: importPhase(payload.value) };
    case 'importPartialResult':
      return { ...envelope, topic: 'import-partial-result', payload: partialResult(payload.value) };
    case 'jobCancellation':
      return { ...envelope, topic: 'job-cancellation', payload: jobCancellation(payload.value) };
    case 'cacheIndexStatus':
      return { ...envelope, topic: 'cache-index-status', payload: payload.value };
    case 'performanceReportReady':
      return { ...envelope, topic: 'performance-report-ready', payload: performanceReport(payload.value) };
    case 'analysisExtractionProgress':
      return { ...envelope, topic: 'analysis-extraction-progress', payload: analysisProgress(payload.value) };
    case 'fileExtractProgress':
      return { ...envelope, topic: 'file-extract-progress', payload: fileProgress(payload.value) };
    case 'capabilityStatusChanged':
      return { ...envelope, topic: 'capability-status-changed', payload: payload.value };
    case 'capabilityProgress':
      return { ...envelope, topic: 'capability-progress', payload: payload.value };
    case 'structureRunChanged':
      return { ...envelope, topic: 'structure-run-changed', payload: structureSignal(payload.value) };
    default:
      throw new Error('Application event payload is required');
  }
}
