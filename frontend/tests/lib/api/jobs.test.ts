import { beforeEach, describe, expect, it, vi } from 'vitest';
import { apiClient } from '@/lib/api/client';
import { COMMANDS } from '@/lib/api/commands';
import { getJobsSnapshot } from '@/lib/api/jobs';

vi.mock('@/lib/api/client', () => ({
  apiClient: {
    request: vi.fn(),
  },
}));

const requestMock = vi.mocked(apiClient.request);

describe('jobs API', () => {
  beforeEach(() => {
    requestMock.mockReset();
  });

  it('getJobsSnapshot calls the correct command with no payload', async () => {
    requestMock.mockResolvedValueOnce([{ id: 'job-1', status: 'running', progress: 42 }] as never);
    const result = await getJobsSnapshot();
    expect(requestMock).toHaveBeenCalledWith(COMMANDS.jobs.GET_JOBS_SNAPSHOT);
    expect(result).toEqual([{ id: 'job-1', status: 'running', progress: 42 }]);
  });
});
