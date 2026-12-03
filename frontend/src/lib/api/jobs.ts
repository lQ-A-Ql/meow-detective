import type { JobActivity } from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';

export async function getJobsSnapshot(): Promise<JobActivity[]> {
  return apiClient.request(COMMANDS.jobs.GET_JOBS_SNAPSHOT);
}
