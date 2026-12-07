import type { QueryClient } from '@tanstack/react-query';
import { subscribeToEvent } from '@/lib/events/subscribers';
import type { ImportPhaseProgress, JobSnapshot, JobActivity } from '@/types/models';
import type {
  CaseClosed,
  JobMessage,
  JobProgress,
  PartitionProgress,
} from '@/gen/proto/meow/events/lifecycle/v1/lifecycle_pb';

const lastEvents = new WeakMap<QueryClient, Map<string, number>>();
export const isActiveJob = (job: JobSnapshot) =>
  job.status === 'pending' || job.status === 'running' || job.status === 'cancelling';

export function jobsSnapshotPollInterval(client: QueryClient, caseId: string) {
  const timestamp = lastEvents.get(client)?.get(caseId);
  return timestamp !== undefined && Date.now() - timestamp < 15_000 ? 10_000 : 1500;
}

export function mergeJobSnapshots(previous: unknown, next: unknown): JobActivity[] {
  const jobs = new Map((previous as JobActivity[] | undefined)?.map((job) => [job.id, job]));
  return (next as JobActivity[]).map((job) => {
    const before = jobs.get(job.id);
    if (!before || !isActiveJob(before) || !isActiveJob(job)) return job;
    return { ...job, progress: Math.max(before.progress, job.progress) };
  });
}

export function subscribeToJobSnapshotEvents(client: QueryClient) {
  const seen = new Map<string, number>();
  lastEvents.set(client, seen);
  const timestamps = new Map<string, Map<string, number>>();

  function acceptTimestamp(caseId: string, jobId: string, ts: string) {
    const timestamp = Date.parse(ts);
    let jobs = timestamps.get(caseId);
    if (!Number.isFinite(timestamp) || timestamp < (jobs?.get(jobId) ?? -Infinity)) return false;
    if (!jobs) {
      jobs = new Map();
      timestamps.set(caseId, jobs);
    }
    jobs.set(jobId, timestamp);
    return true;
  }

  function updateJob(caseId: string, jobId: string, ts: string, update: (job: JobSnapshot) => JobSnapshot) {
    if (!acceptTimestamp(caseId, jobId, ts)) return;
    const key = ['jobs', 'snapshot', caseId];
    const jobs = client.getQueryData<JobSnapshot[]>(key);
    if (!jobs?.some((job) => job.id === jobId && isActiveJob(job))) return;
    seen.set(caseId, Date.now());
    client.setQueryData(
      key,
      jobs.map((job) => (job.id === jobId && isActiveJob(job) ? update(job) : job)),
    );
  }

  const unsubs = [
    subscribeToEvent<JobProgress>('job-progress', ({ ts, payload }) => {
      updateJob(payload.caseId, payload.jobId, ts, (job) => ({
        ...job,
        progress: Math.max(job.progress, payload.progress),
        detail: payload.detail,
      }));
    }),
    subscribeToEvent<ImportPhaseProgress>('import-phase-progress', ({ ts, payload }) => {
      updateJob(payload.caseId, payload.jobId, ts, (job) => ({
        ...job,
        progress: Math.max(job.progress, payload.percent),
      }));
    }),
    subscribeToEvent<PartitionProgress>('partition-progress', ({ ts, payload }) => {
      updateJob(payload.caseId, payload.jobId, ts, (job) => ({
        ...job,
        currentPartition: payload.currentPartition,
        completedPartitions: payload.completedPartitions,
        totalPartitions: payload.totalPartitions,
        partitionProgress: payload.partitionProgress,
      }));
    }),
    ...(['job-created', 'job-started', 'job-completed', 'job-failed', 'job-cancelled'] as const).map((topic) =>
      subscribeToEvent<JobMessage>(topic, ({ ts, payload }) => {
        if (!acceptTimestamp(payload.caseId, payload.jobId, ts)) return;
        void client.invalidateQueries({ queryKey: ['jobs', 'snapshot', payload.caseId] });
      }),
    ),
    subscribeToEvent<CaseClosed>('case-closed', ({ payload }) => {
      timestamps.delete(payload.caseId);
      seen.delete(payload.caseId);
    }),
  ];
  return () => {
    unsubs.forEach((unsubscribe) => unsubscribe());
    lastEvents.delete(client);
  };
}
