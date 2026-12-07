import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it } from 'vitest';
import type { MessageInitShape } from '@bufbuild/protobuf';
import { JobSnapshotSchema, JobStatus } from '@/gen/proto/meow/jobs/v1/jobs_pb';
import { EventFrameSchema } from '@/gen/proto/meow/events/v1/events_pb';
import { ImportPhase, ImportPhaseState } from '@/gen/proto/meow/events/imports/v1/import_pb';
import { RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import { decodeProto, encodeProto } from '@/lib/api/protobuf';
import { jobSnapshot } from '@/lib/api/jobs-codec';
import { applicationEvent } from '@/lib/events/event-codec';
import { eventBus } from '@/lib/events/bus';
import { subscribeToJobSnapshotEvents } from '@/features/jobs/job-snapshot-events';
import { createImportEventStateStore } from '@/features/jobs/import-event-store';
import { buildBottomDrawerModel } from '@/features/jobs/model/bottom-drawer-model';
import { activeJobProgress } from '@/features/jobs/model/job-progress';
import type { JobSnapshot } from '@/types/jobs';
import i18n from '@/i18n';

function snapshot(input: MessageInitShape<typeof JobSnapshotSchema> = {}) {
  return jobSnapshot(
    decodeProto(
      JobSnapshotSchema,
      encodeProto(JobSnapshotSchema, {
        id: 'job',
        name: 'Evidence import',
        status: JobStatus.RUNNING,
        progress: 30,
        ...input,
      }),
    ),
  );
}

function publish(payload: MessageInitShape<typeof EventFrameSchema>['payload']) {
  const timestamp = '2026-12-08T04:00:00Z';
  const frame = decodeProto(
    EventFrameSchema,
    encodeProto(EventFrameSchema, {
      eventId: 'event',
      timestamp,
      payload,
    }),
  );
  eventBus.publishEvent(applicationEvent(frame));
}

function drawer(jobs: JobSnapshot[], store = createImportEventStateStore('case')) {
  return buildBottomDrawerModel({
    drawerOpen: true,
    toggleDrawer() {},
    jobs,
    importSignals: store.getSnapshot(),
    t: i18n.t,
  });
}

describe('official job progress inputs', () => {
  it('updates known job snapshots without creating tasks from progress events', () => {
    const client = new QueryClient();
    const key = ['jobs', 'snapshot', 'case'];
    client.setQueryData(key, [snapshot()]);
    const disconnect = subscribeToJobSnapshotEvents(client);
    const store = createImportEventStateStore('case');
    store.connect();
    try {
      publish({
        case: 'jobProgress',
        value: { caseId: 'case', jobId: 'job', progress: 50, detail: 'Enumerating files' },
      });
      expect(client.getQueryData<JobSnapshot[]>(key)?.[0].progress).toBe(50);
      expect(store.getSnapshot().phasesByJob).toEqual({});
      expect(drawer([], store).runningJobs).toEqual([]);
      publish({ case: 'jobProgress', value: { caseId: 'case', jobId: 'unregistered', progress: 90 } });
      expect(client.getQueryData<JobSnapshot[]>(key)).toHaveLength(1);
    } finally {
      disconnect();
      store.disconnect();
      client.clear();
    }
  });

  it('uses generated import phase events and leaves unknown finalization progress indeterminate', () => {
    const store = createImportEventStateStore('case');
    store.connect();
    try {
      publish({
        case: 'importPhaseProgress',
        value: {
          caseId: 'case',
          jobId: 'job',
          phase: ImportPhase.FINALIZE,
          state: ImportPhaseState.RUNNING,
          percent: 99,
          metrics: { rowsProcessed: 18_446_744_073_709_551_615n },
        },
      });
      const model = drawer([snapshot()], store);
      expect(model.activePhase?.metrics.rowsProcessed).toBe(18_446_744_073_709_551_615n);
      expect(activeJobProgress(model.activeJob!, model.activePhase)).toBeNull();
    } finally {
      store.disconnect();
    }
  });

  it('preserves partial and diagnostic outcomes without presenting them as complete progress', () => {
    const complete = snapshot({ status: JobStatus.COMPLETED, progress: 100 });
    expect(activeJobProgress(complete)).toBe(100);
    for (const change of [{ partial: true }, { warningCount: 1 }, { skippedCount: 1 }, { failedCount: 1 }]) {
      const job = snapshot({ status: JobStatus.COMPLETED, progress: 100, ...change });
      const model = drawer([job]);
      expect(model.completedJobs).toEqual([]);
      expect(model.warningJobs[0]).toMatchObject({ ...job, status: 'warning', progress: 99 });
      expect(model.warningIssues).toHaveLength(1);
      expect(activeJobProgress(job)).toBe(99);
    }
    const cancelled = snapshot({ status: JobStatus.CANCELLED, progress: 60 });
    expect(activeJobProgress(cancelled)).toBe(60);
  });

  it.each([RunState.QUEUED, RunState.RUNNING])(
    'keeps structure run state %s independent of native phase events',
    (state) => {
      const store = createImportEventStateStore('case');
      store.connect();
      try {
        publish({
          case: 'importPhaseProgress',
          value: {
            caseId: 'case',
            jobId: 'job',
            phase: ImportPhase.FINALIZE,
            state: ImportPhaseState.COMPLETED,
            percent: 100,
            metrics: {},
          },
        });
        const job = snapshot({
          status: state === RunState.QUEUED ? JobStatus.PENDING : JobStatus.RUNNING,
          partial: true,
          warningCount: 1,
          structureRun: { caseId: 'case', runId: 'run', attemptId: 'attempt', state },
        });
        const model = drawer([job], store);
        expect(model.activeJob).toBe(job);
        expect(model.activePhase).toBeUndefined();
        expect(model.warningJobs).toEqual([]);
        expect(model.completedJobs).toEqual([]);
        expect(model.warningIssues).toHaveLength(1);
        expect(model.headline).toBe(i18n.t(`structureRun.states.${job.structureRun!.state}`));
      } finally {
        store.disconnect();
      }
    },
  );
});
