import { JobsSnapshotRequestSchema, JobsSnapshotResponseSchema } from '@/gen/proto/meow/jobs/v1/jobs_pb';
import { protobufValue } from './protobuf';
import { jobActivity } from './jobs-codec';
import { COMMANDS } from './commands';
import { apiClient } from './client';

export async function getJobsSnapshot(caseId: string) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.jobs.GET_JOBS_SNAPSHOT,
        JobsSnapshotRequestSchema,
        { caseId },
        JobsSnapshotResponseSchema,
      )
    ).result,
  ).entries.map(jobActivity);
}
