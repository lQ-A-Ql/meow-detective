import { create } from '@bufbuild/protobuf';
import { createElement } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { useJobsSnapshot, useTraceItems, useWarnings } from '@/features/jobs/hooks';
import type { JobActivity } from '@/types/models';
import { TraceItemSchema, WarningItemSchema } from '@/gen/proto/meow/jobs/v1/jobs_pb';

describe('jobs hooks', () => {
  it('projects warnings and trace from one shared job snapshot', () => {
    const client = new QueryClient();
    const warning = create(WarningItemSchema, { id: 'job-1', title: 'Import warning', detail: 'One unavailable file' });
    const trace = create(TraceItemSchema, { id: 'job-1', ts: '2026-12-03T00:00:00Z', message: 'Import completed' });
    const jobs: JobActivity[] = [
      {
        id: 'job-1',
        name: 'Import',
        scope: 'Case ingest',
        progress: 100,
        status: 'completed',
        detail: 'Completed',
        warningCount: 1,
        skippedCount: 0,
        failedCount: 0,
        partial: true,
        warning,
        trace,
      },
    ];
    client.setQueryData(['jobs', 'snapshot', null], jobs);
    const wrapper = ({ children }: { children: React.ReactNode }) =>
      createElement(QueryClientProvider, { client }, children);
    const { result, unmount } = renderHook(
      () => ({
        jobs: useJobsSnapshot(),
        warnings: useWarnings(),
        trace: useTraceItems(),
      }),
      { wrapper },
    );
    expect(result.current.jobs.data).toEqual(jobs);
    expect(result.current.warnings.data).toEqual([warning]);
    expect(result.current.trace.data).toEqual([trace]);
    expect(client.getQueryCache().getAll()).toHaveLength(1);
    expect(result.current.jobs.fetchStatus).toBe('idle');
    unmount();
    client.clear();
  });

  it('does not fetch without an active case', () => {
    const client = new QueryClient();
    const wrapper = ({ children }: { children: React.ReactNode }) =>
      createElement(QueryClientProvider, { client }, children);
    const { result, unmount } = renderHook(() => useJobsSnapshot(), { wrapper });
    expect(result.current.fetchStatus).toBe('idle');
    expect(result.current.data).toBeUndefined();
    unmount();
    client.clear();
  });
});
