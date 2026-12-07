import type { JobSnapshot as WireJob, JobActivity } from '@/gen/proto/meow/jobs/v1/jobs_pb';
import { runReference } from './structure-codec';

const statuses = [
  'unspecified',
  'pending',
  'running',
  'completed',
  'failed',
  'warning',
  'cancelling',
  'cancelled',
] as const;

type JobModel = Omit<WireJob, '$typeName' | 'status' | 'structureRun'> & {
  status: Exclude<(typeof statuses)[number], 'unspecified'>;
  structureRun?: ReturnType<typeof runReference>;
};

export function jobSnapshot(value: WireJob): JobModel {
  const status = statuses[value.status];
  if (!status || status === 'unspecified') throw new Error('Unknown job status');
  return { ...value, status, structureRun: value.structureRun && runReference(value.structureRun) };
}

export function jobActivity(value: JobActivity) {
  if (!value.job || !value.trace) throw new Error('Incomplete job activity');
  return { ...jobSnapshot(value.job), warning: value.warning, trace: value.trace };
}
