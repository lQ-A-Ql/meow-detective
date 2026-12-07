import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it } from 'vitest';
import { create, fromBinary, toBinary, type MessageInitShape } from '@bufbuild/protobuf';
import { eventBus } from '@/lib/events/bus';
import { applicationEvent } from '@/lib/events/event-codec';
import { EventFrameSchema } from '@/gen/proto/meow/events/v1/events_pb';
import {
  jobsSnapshotPollInterval,
  mergeJobSnapshots,
  subscribeToJobSnapshotEvents,
} from '@/features/jobs/job-snapshot-events';
import type { JobSnapshot } from '@/types/models';

const job: JobSnapshot = {
  id: 'import-1',
  name: 'Import',
  scope: '',
  status: 'running',
  progress: 30,
  detail: '',
  warningCount: 0,
  skippedCount: 0,
  failedCount: 0,
  partial: false,
};

function publishFrame(payload: MessageInitShape<typeof EventFrameSchema>['payload'], timestamp: string) {
  const frame = create(EventFrameSchema, { eventId: timestamp, timestamp, payload });
  eventBus.publishEvent(applicationEvent(fromBinary(EventFrameSchema, toBinary(EventFrameSchema, frame))));
}

describe('event-driven task snapshots', () => {
  it('orders task and partition progress within the originating case', () => {
    const client = new QueryClient();
    const key = ['jobs', 'snapshot', 'case-1'];
    client.setQueryData(key, [job]);
    const disconnect = subscribeToJobSnapshotEvents(client);
    try {
      publishFrame(
        { case: 'jobProgress', value: { caseId: 'case-1', jobId: job.id, progress: 40 } },
        '2026-11-24T04:00:02Z',
      );
      expect(client.getQueryData<JobSnapshot[]>(key)?.[0].progress).toBe(40);
      eventBus.publishEvent({
        eventId: 'partition',
        topic: 'partition-progress',
        ts: '2026-11-24T04:00:01Z',
        payload: {
          caseId: 'case-1',
          jobId: job.id,
          currentPartition: '2',
          completedPartitions: 1,
          totalPartitions: 2,
          partitionProgress: 50,
        },
      });
      expect(client.getQueryData<JobSnapshot[]>(key)?.[0].currentPartition).toBeUndefined();
      publishFrame(
        {
          case: 'partitionProgress',
          value: {
            caseId: 'case-1',
            jobId: job.id,
            currentPartition: '2',
            completedPartitions: 1,
            totalPartitions: 2,
            partitionProgress: 50,
          },
        },
        '2026-11-24T04:00:03Z',
      );
      expect(client.getQueryData<JobSnapshot[]>(key)?.[0].currentPartition).toBe('2');
    } finally {
      disconnect();
      client.clear();
    }
  });

  it('updates known jobs immediately and reduces polling while events arrive', () => {
    const client = new QueryClient();
    const key = ['jobs', 'snapshot', 'case-1'];
    client.setQueryData(key, [job]);
    client.setQueryData(['jobs', 'snapshot', 'case-2'], [{ ...job, id: 'other' }]);
    const disconnect = subscribeToJobSnapshotEvents(client);
    try {
      eventBus.publishEvent({
        eventId: 'progress',
        topic: 'job-progress',
        ts: '2026-11-23T10:00:02Z',
        payload: { caseId: 'case-1', jobId: job.id, progress: 50, detail: 'Enumerating' },
      });
      expect(client.getQueryData<JobSnapshot[]>(key)?.[0].progress).toBe(50);
      expect(jobsSnapshotPollInterval(client, 'case-1')).toBe(10_000);
      expect(jobsSnapshotPollInterval(client, 'case-2')).toBe(1500);
      eventBus.publishEvent({
        eventId: 'old',
        topic: 'job-progress',
        ts: '2026-11-23T10:00:01Z',
        payload: { caseId: 'case-1', jobId: job.id, progress: 80, detail: 'Older event' },
      });
      expect(client.getQueryData<JobSnapshot[]>(key)?.[0].detail).toBe('Enumerating');
      eventBus.publishEvent({
        eventId: 'complete',
        topic: 'job-completed',
        ts: '2026-11-23T10:00:03Z',
        payload: { caseId: 'case-1', jobId: job.id, message: '' },
      });
      expect(client.getQueryState(key)?.isInvalidated).toBe(true);
    } finally {
      disconnect();
      client.clear();
    }
  });

  it('preserves measured progress across snapshot races while accepting terminal snapshots', () => {
    expect(mergeJobSnapshots([{ ...job, progress: 70 }], [job])[0].progress).toBe(70);
    expect(
      mergeJobSnapshots([{ ...job, progress: 70 }], [{ ...job, status: 'completed', progress: 100 }])[0].status,
    ).toBe('completed');
  });

  it('keeps terminal jobs terminal when delayed progress arrives', () => {
    const client = new QueryClient();
    const key = ['jobs', 'snapshot', 'case-1'];
    client.setQueryData(key, [{ ...job, status: 'cancelled', progress: 60 }]);
    const disconnect = subscribeToJobSnapshotEvents(client);
    try {
      eventBus.publishEvent({
        eventId: 'late',
        topic: 'job-progress',
        ts: '2026-11-23T10:00:00Z',
        payload: { caseId: 'case-1', jobId: job.id, progress: 99, detail: '' },
      });
      expect(client.getQueryData<JobSnapshot[]>(key)?.[0].progress).toBe(60);
      expect(client.getQueryData<JobSnapshot[]>(key)?.[0].status).toBe('cancelled');
    } finally {
      disconnect();
      client.clear();
    }
  });

  it('isolates equal job IDs and event ordering between two real QueryClient caches', () => {
    const client = new QueryClient();
    const first = ['jobs', 'snapshot', 'case-a'];
    const second = ['jobs', 'snapshot', 'case-b'];
    client.setQueryData(first, [job]);
    client.setQueryData(second, [job]);
    const disconnect = subscribeToJobSnapshotEvents(client);
    try {
      publishFrame(
        { case: 'jobProgress', value: { caseId: 'case-a', jobId: job.id, progress: 60, detail: 'A' } },
        '2026-12-07T04:00:20Z',
      );
      expect(client.getQueryData<JobSnapshot[]>(second)?.[0].progress).toBe(30);
      expect(jobsSnapshotPollInterval(client, 'case-b')).toBe(1500);
      publishFrame(
        { case: 'jobProgress', value: { caseId: 'case-b', jobId: job.id, progress: 50, detail: 'B' } },
        '2026-12-07T04:00:10Z',
      );
      expect(client.getQueryData<JobSnapshot[]>(first)?.[0].detail).toBe('A');
      expect(client.getQueryData<JobSnapshot[]>(second)?.[0].detail).toBe('B');
      publishFrame(
        { case: 'jobProgress', value: { caseId: 'case-a', jobId: job.id, progress: 99, detail: 'old' } },
        '2026-12-07T04:00:15Z',
      );
      expect(client.getQueryData<JobSnapshot[]>(first)?.[0].progress).toBe(60);
      publishFrame(
        {
          case: 'partitionProgress',
          value: { caseId: 'case-b', jobId: job.id, currentPartition: 'B-partition', partitionProgress: 45 },
        },
        '2026-12-07T04:00:11Z',
      );
      expect(client.getQueryData<JobSnapshot[]>(first)?.[0].currentPartition).toBeUndefined();
      expect(client.getQueryData<JobSnapshot[]>(second)?.[0].currentPartition).toBe('B-partition');
      publishFrame(
        { case: 'jobCompleted', value: { caseId: 'case-a', jobId: job.id, detail: 'complete' } },
        '2026-12-07T04:00:21Z',
      );
      expect(client.getQueryState(first)?.isInvalidated).toBe(true);
      expect(client.getQueryState(second)?.isInvalidated).toBe(false);
      publishFrame({ case: 'caseClosed', value: { caseId: 'case-a' } }, '2026-12-07T04:00:22Z');
      publishFrame(
        { case: 'jobProgress', value: { caseId: 'case-b', jobId: job.id, progress: 99 } },
        '2026-12-07T04:00:09Z',
      );
      expect(client.getQueryData<JobSnapshot[]>(second)?.[0].progress).toBe(50);
      expect(jobsSnapshotPollInterval(client, 'case-b')).toBe(10_000);
    } finally {
      disconnect();
      client.clear();
    }
  });

  it('rejects task messages without their originating case before changing a query', () => {
    const client = new QueryClient();
    const key = ['jobs', 'snapshot', 'case-a'];
    client.setQueryData(key, [job]);
    const disconnect = subscribeToJobSnapshotEvents(client);
    try {
      for (const payload of [
        { case: 'jobProgress', value: { jobId: job.id, progress: 90 } },
        { case: 'partitionProgress', value: { jobId: job.id, partitionProgress: 90 } },
        { case: 'jobCompleted', value: { jobId: job.id } },
      ] as const) {
        expect(() => publishFrame(payload, '2026-12-07T04:00:00Z')).toThrow('Job event identity is required');
      }
      expect(client.getQueryData<JobSnapshot[]>(key)?.[0].progress).toBe(30);
      expect(client.getQueryState(key)?.isInvalidated).toBe(false);
    } finally {
      disconnect();
      client.clear();
    }
  });
});
