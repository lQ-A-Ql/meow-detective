import caseHome from '../case-home.json';
import * as caseSession from '../case-session';
import importDialog from '../import-dialog.json';
import platformData from '../data3.json';
import {
  CloseCaseResponseSchema,
  CreateCaseRequestSchema,
  CreateCaseResponseSchema,
  DeleteCaseResponseSchema,
  DeleteDataSourceResponseSchema,
  GetCurrentCaseResponseSchema,
  GetRecentCasesResponseSchema,
  OpenCaseRequestSchema,
  OpenCaseResponseSchema,
  RemoveCaseFromListResponseSchema,
} from '@/gen/proto/meow/cases/v1/lifecycle_pb';
import {
  GetCaseMetricsResponseSchema,
  GetDataSourcesResponseSchema,
  GetRecentObjectsResponseSchema,
  RenameDataSourceRequestSchema,
  RenameDataSourceResponseSchema,
} from '@/gen/proto/meow/sources/v1/sources_pb';
import { JobsSnapshotResponseSchema, JobStatus } from '@/gen/proto/meow/jobs/v1/jobs_pb';
import {
  CapabilityKind,
  CapabilityMatrixResponseSchema,
  CapabilityState,
} from '@/gen/proto/meow/capability/v1/capability_pb';
import { ImportDataSourceResponseSchema, ListLocalDisksResponseSchema } from '@/gen/proto/meow/imports/v1/imports_pb';
import { SubscribeEventsResponseSchema, UnsubscribeEventsResponseSchema } from '@/gen/proto/meow/events/v1/events_pb';
import { RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import {
  asBigInt,
  decode,
  encodeProto,
  fileRef,
  MOCK_GENERATION,
  ok,
  sourceCapture,
  type MockHandler,
} from '../proto-util';

const dataSourceNames = new Map<string, string>(caseHome.dataSources.map((source) => [source.id, source.name]));

function sourceItems() {
  return caseHome.dataSources.map((source) => ({
    id: source.id,
    name: dataSourceNames.get(source.id) ?? source.name,
    kind: source.kind,
    sourcePath: source.sourcePath,
    importedAt: source.importedAt,
    fileCount: asBigInt(source.fileCount),
    platform: source.platform,
    profile: source.profile,
    importState: source.importState,
    sourceHash: source.sourceHash,
    hashStatus: source.hashStatus,
    warnings: [],
    linuxRootMounts: [],
    capture: sourceCapture(source.id),
    catalogGeneration: MOCK_GENERATION,
    partitions: (source.partitions ?? []).map((part) => ({
      index: part.index,
      name: part.name,
      kindLabel: part.kindLabel,
      status: part.status,
      offset: asBigInt(part.offset),
      length: asBigInt(part.length),
      filesystem: part.filesystem,
    })),
  }));
}

function capabilityRows(dataSourceId: string) {
  const ready = dataSourceId !== 'source-mock-android';
  const state = ready ? CapabilityState.READY : CapabilityState.RUNNING;
  return [
    CapabilityKind.CATALOG,
    CapabilityKind.SEARCH,
    CapabilityKind.TIMELINE,
    CapabilityKind.GRAPH,
    CapabilityKind.PLATFORM_FACTS,
    CapabilityKind.ARTIFACTS,
  ].map((capability) => ({
    dataSourceId,
    capability,
    state,
    revision: 1n,
    derived: false,
    updatedAt: '2026-10-10T11:45:00Z',
    ...(ready
      ? {}
      : { progress: { stage: 'catalog', completed: 64n, total: 100n, message: 'Enumerating ext4 metadata' } }),
  }));
}

const jobStatusMap: Record<string, JobStatus> = {
  pending: JobStatus.PENDING,
  running: JobStatus.RUNNING,
  completed: JobStatus.COMPLETED,
  failed: JobStatus.FAILED,
  warning: JobStatus.WARNING,
  cancelling: JobStatus.CANCELLING,
  cancelled: JobStatus.CANCELLED,
};

export const caseAndJobsHandlers: Record<string, MockHandler> = {
  subscribe_events: () => ok(SubscribeEventsResponseSchema, { subscriptionId: 'mock-sub-1' }),
  unsubscribe_events: () => ok(UnsubscribeEventsResponseSchema, true),

  get_current_case: () => {
    const current = caseSession.currentCase();
    return ok(GetCurrentCaseResponseSchema, { current: current ?? undefined });
  },
  get_case_metrics: () =>
    ok(GetCaseMetricsResponseSchema, {
      dataSourceCount: asBigInt(caseHome.metrics.dataSourceCount),
      indexedFileCount: asBigInt(caseHome.metrics.indexedFileCount),
      timelineEventCount: asBigInt(caseHome.metrics.timelineEventCount),
      artifactCount: asBigInt(caseHome.metrics.artifactCount),
    }),
  get_recent_objects: () =>
    ok(GetRecentObjectsResponseSchema, {
      items: [
        {
          id: 'object-mock-001',
          title: 'powershell.exe',
          detail: 'Windows\\System32 · Process artifact',
          time: '11:42',
          kind: 'file',
          fileRef: fileRef('source-mock-e01', 'mock-file-pwsh'),
        },
        {
          id: 'object-mock-002',
          title: 'Suspicious logon event',
          detail: 'Security.evtx · Event ID 4624',
          time: '11:35',
          kind: 'artifact',
          fileRef: fileRef('source-mock-e01', 'mock-file-sec'),
        },
        {
          id: 'object-mock-003',
          title: '10.20.8.14 → 10.20.8.21',
          detail: 'Network relation · verified',
          time: '11:21',
          kind: 'timeline',
          fileRef: fileRef('source-mock-linux', 'mock-file-net'),
        },
      ],
    }),
  get_recent_cases: () => ok(GetRecentCasesResponseSchema, { items: caseHome.recentCases }),
  get_data_sources: () => ok(GetDataSourcesResponseSchema, { items: sourceItems() }),
  create_case: (payload) => {
    const req = decode(CreateCaseRequestSchema, payload);
    const created = caseSession.createCase({ name: req.name, caseRoot: req.caseRoot });
    return ok(CreateCaseResponseSchema, created);
  },
  open_case: (payload) => {
    const req = decode(OpenCaseRequestSchema, payload);
    const opened = caseSession.openCase({ caseRoot: req.caseRoot });
    return ok(OpenCaseResponseSchema, opened);
  },
  close_case: () => {
    caseSession.closeCase();
    return ok(CloseCaseResponseSchema, {});
  },
  rename_data_source: (payload) => {
    const req = decode(RenameDataSourceRequestSchema, payload);
    dataSourceNames.set(req.dataSourceId, req.name);
    return ok(RenameDataSourceResponseSchema, {});
  },
  delete_case: () => ok(DeleteCaseResponseSchema, {}),
  remove_case_from_list: () => ok(RemoveCaseFromListResponseSchema, {}),
  delete_data_source: () => ok(DeleteDataSourceResponseSchema, {}),

  get_jobs_snapshot: () =>
    ok(JobsSnapshotResponseSchema, {
      entries: [
        ...caseHome.jobs.map((job) => ({
          job: {
            id: job.id,
            name: job.name,
            scope: job.scope,
            progress: job.progress,
            status: jobStatusMap[job.status] ?? JobStatus.RUNNING,
            detail: job.detail,
            warningCount: job.warningCount,
            skippedCount: job.skippedCount,
            failedCount: job.failedCount,
            partial: job.partial,
            currentPartition: job.currentPartition,
            completedPartitions: job.completedPartitions,
            totalPartitions: job.totalPartitions,
            partitionProgress: job.partitionProgress,
          },
        })),
        {
          warning: {
            id: 'warning-mock-001',
            title: 'Android source still importing',
            detail: 'Search and timeline projections are in progress.',
          },
        },
        ...platformData.traceItems.map((trace) => ({
          trace: {
            id: trace.id,
            ts: trace.ts,
            message: trace.message,
          },
        })),
      ],
    }),

  get_source_capabilities: () =>
    ok(CapabilityMatrixResponseSchema, {
      sources: caseHome.dataSources.flatMap((source) => capabilityRows(source.id)),
    }),
  retry_source_capability: () =>
    ok(CapabilityMatrixResponseSchema, {
      sources: capabilityRows('source-mock-android'),
    }),

  list_local_disks: () =>
    ok(ListLocalDisksResponseSchema, {
      items: importDialog.localDisks.map((disk, index) => ({
        diskNumber: index,
        path: String((disk as { path?: string }).path ?? `\\\\.\\PhysicalDrive${index}`),
        size: asBigInt((disk as { size?: number | string }).size ?? 512_000_000_000),
      })),
    }),
  import_data_source: () =>
    encodeProto(ImportDataSourceResponseSchema, {
      jobId: 'job-mock-import',
      result: {
        case: 'value',
        value: {
          caseId: caseHome.currentCase.id,
          runId: 'run-mock-import',
          attemptId: 'attempt-1',
          state: RunState.RUNNING,
        },
      },
    }),
};
