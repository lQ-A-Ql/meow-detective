import { QueryClient, QueryObserver } from '@tanstack/react-query';
import { describe, expect, it } from 'vitest';
import { create } from '@bufbuild/protobuf';
import { invalidateEventProjectionQueries } from '@/lib/query/cache-invalidation';
import { ANALYSIS_QUERY_OPTIONS } from '@/features/analysis/query-options';
import type { CapabilityMatrix } from '@/types/models';
import {
  CapabilityKind,
  CapabilityState,
  CapabilityMatrixSchema,
  CapabilityProgressSchema,
} from '@/gen/proto/meow/capability/v1/capability_pb';

describe('published analysis cache', () => {
  it.each([CapabilityState.READY, CapabilityState.PARTIAL])(
    'refreshes an inactive zero result after %s publication',
    async (state) => {
      const client = new QueryClient();
      const queryKey = ['analysis', 'browser-history', 'case-a', 'source-a', 'windows', 0, 200];
      const foreignKey = ['analysis', 'browser-history', 'case-a', 'source-b', 'windows', 0, 200];
      const options = {
        queryKey,
        ...ANALYSIS_QUERY_OPTIONS,
        queryFn: async () => client.getQueryData<number>(['published-count', 'source-a']) ?? 0,
      };
      client.setQueryData(foreignKey, 0);
      await client.fetchQuery(options);
      expect(client.getQueryData(queryKey)).toBe(0);

      client.setQueryData(['published-count', 'source-a'], 1695);
      invalidateEventProjectionQueries(client, 'capability-status-changed', {
        caseId: 'case-a',
        dataSourceId: 'source-a',
        capability: CapabilityKind.ARTIFACTS,
        state,
      });
      expect(client.getQueryData(queryKey)).toBe(0);
      const observer = new QueryObserver(client, options);
      const refreshed = new Promise<number>((resolve) => {
        const unsubscribe = observer.subscribe((result) => {
          if (!result.isFetching && result.data === 1695) {
            unsubscribe();
            resolve(result.data);
          }
        });
      });
      expect(await refreshed).toBe(1695);
      expect(client.getQueryState(foreignKey)?.isInvalidated).toBe(false);
      client.clear();
    },
  );

  it('reuses a current result when the page mounts again', async () => {
    const client = new QueryClient();
    let reads = 0;
    const options = {
      queryKey: ['analysis', 'browser-history', 'case-a', 'source-a'],
      ...ANALYSIS_QUERY_OPTIONS,
      queryFn: async () => {
        reads += 1;
        return 1695;
      },
    };
    await client.fetchQuery(options);
    const observer = new QueryObserver(client, options);
    const unsubscribe = observer.subscribe(() => {});
    expect(observer.getCurrentResult().data).toBe(1695);
    expect(observer.getCurrentResult().isFetching).toBe(false);
    expect(reads).toBe(1);
    unsubscribe();
    client.clear();
  });

  it('replaces an initial query still reading the previous generation at publication', async () => {
    const client = new QueryClient();
    let finishPrevious: ((count: number) => void) | undefined;
    const previous = new Promise<number>((resolve) => {
      finishPrevious = resolve;
    });
    let reads = 0;
    const options = {
      queryKey: ['analysis', 'browser-history', 'case-a', 'source-a'],
      ...ANALYSIS_QUERY_OPTIONS,
      queryFn: () => {
        reads += 1;
        return reads === 1 ? previous : Promise.resolve(1695);
      },
    };
    const observer = new QueryObserver(client, options);
    const unsubscribe = observer.subscribe(() => {});
    expect(reads).toBe(1);
    invalidateEventProjectionQueries(client, 'capability-status-changed', {
      caseId: 'case-a',
      dataSourceId: 'source-a',
      capability: CapabilityKind.ARTIFACTS,
      state: CapabilityState.PARTIAL,
    });
    finishPrevious?.(0);
    await previous;
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(observer.getCurrentResult().data).toBe(1695);
    expect(reads).toBe(2);
    unsubscribe();
    client.clear();
  });

  it('patches source-specific capability progress without invalidating the matrix on every frame', () => {
    const client = new QueryClient();
    const queryKey = ['capability', 'matrix', 'case-a'];
    const matrix = create(CapabilityMatrixSchema, {
      sources: [
        {
          dataSourceId: 'derived-a',
          capability: CapabilityKind.TIMELINE,
          state: CapabilityState.RUNNING,
          revision: 2n,
          derived: false,
          updatedAt: '2026-12-01T00:00:00Z',
          activeAttempt: { runId: 'run-a', attemptId: 'attempt-a', state: CapabilityState.RUNNING },
        },
      ],
    });
    client.setQueryData(queryKey, matrix);
    let reads = 0;
    const observer = new QueryObserver(client, {
      queryKey,
      staleTime: Infinity,
      queryFn: async () => {
        reads += 1;
        return matrix;
      },
    });
    const unsubscribe = observer.subscribe(() => {});

    invalidateEventProjectionQueries(client, 'capability-progress', {
      caseId: 'case-a',
      dataSourceId: 'derived-a',
      capability: CapabilityKind.TIMELINE,
      done: 8n,
      total: 20n,
      phase: 'events',
      attemptId: 'attempt-a',
    });

    expect(client.getQueryData<CapabilityMatrix>(queryKey)?.sources[0].activeAttempt?.progress).toEqual(
      create(CapabilityProgressSchema, { done: 8n, total: 20n, phase: 'events' }),
    );
    expect(client.getQueryState(queryKey)?.isInvalidated).toBe(false);
    expect(reads).toBe(0);
    invalidateEventProjectionQueries(client, 'capability-progress', {
      caseId: 'case-a',
      dataSourceId: 'derived-a',
      capability: CapabilityKind.TIMELINE,
      done: 99n,
      attemptId: 'previous-attempt',
    });
    expect(client.getQueryData<CapabilityMatrix>(queryKey)?.sources[0].activeAttempt?.progress?.done).toBe(8n);
    expect(reads).toBe(0);
    unsubscribe();
    client.clear();
  });
});
