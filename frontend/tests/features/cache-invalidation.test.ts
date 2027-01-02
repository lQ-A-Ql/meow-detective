import { QueryClient } from '@tanstack/react-query';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  PROJECTION_EVENT_TOPICS,
  invalidateEventProjectionQueries,
  invalidateImportProjectionQueries,
  invalidatePartialResultQueries,
  invalidatePostJobProjectionQueries,
  timelineQueryKeys,
} from '@/lib/query/cache-invalidation';
import { CapabilityKind, CapabilityState, type PartialResult } from '@/types/models';

function createClient() {
  const queryClient = new QueryClient();
  const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries');
  return { queryClient, invalidateSpy };
}

function invalidatedKeys(invalidateSpy: ReturnType<typeof vi.spyOn>): unknown[][] {
  return invalidateSpy.mock.calls.map(([filters]: [{ queryKey?: unknown }?]) => {
    const key = filters?.queryKey;
    return Array.isArray(key) ? key : [];
  });
}

describe('projection cache invalidation', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it('subscribes every terminal job event to projection invalidation', () => {
    expect(PROJECTION_EVENT_TOPICS).toEqual(expect.arrayContaining(['job-completed', 'job-failed', 'job-cancelled']));
  });

  it('uses one canonical timeline events query key builder', () => {
    expect(timelineQueryKeys.events()).toEqual(['timeline', 'events', null, 0, 100, null, null, null]);
    expect(
      timelineQueryKeys.events({ offset: 10, limit: 25, timeStart: 'a', timeEnd: 'b', eventType: 'FileAccess' }),
    ).toEqual(['timeline', 'events', null, 10, 25, 'a', 'b', 'FileAccess']);
    for (const key of [timelineQueryKeys.events, timelineQueryKeys.facets]) {
      expect(key({ batchId: 'a' })).not.toEqual(key());
      expect(key({ batchId: 'a' })).not.toEqual(key({ batchId: 'ab' }));
    }
  });

  it('invalidates the import projections used by files, timeline, artifacts, search, and analysis', () => {
    const { queryClient, invalidateSpy } = createClient();

    invalidateImportProjectionQueries(queryClient);

    expect(invalidatedKeys(invalidateSpy)).toEqual([
      ['case', 'data-sources'],
      ['case', 'metrics'],
      ['case', 'recent-objects'],
      ['files'],
      ['timeline'],
      ['artifacts'],
      ['search'],
      ['analysis'],
      ['graph'],
      ['capability', 'matrix'],
      ['infrastructure'],
    ]);
  });

  it('invalidates post-job projections and job diagnostic queries', () => {
    const { queryClient, invalidateSpy } = createClient();

    invalidatePostJobProjectionQueries(queryClient);

    expect(invalidatedKeys(invalidateSpy)).toEqual([
      ['case', 'data-sources'],
      ['case', 'metrics'],
      ['case', 'recent-objects'],
      ['files'],
      ['timeline'],
      ['artifacts'],
      ['search'],
      ['analysis'],
      ['graph'],
      ['capability', 'matrix'],
      ['infrastructure'],
    ]);
  });

  it('maps ready import partial results to key-aware projection invalidations', () => {
    const { queryClient, invalidateSpy } = createClient();
    const result: Pick<PartialResult, 'kind' | 'freshness'> = { kind: 'timelineEvents', freshness: 'ready' };

    invalidatePartialResultQueries(queryClient, result);
    expect(invalidateSpy).not.toHaveBeenCalled();

    vi.advanceTimersByTime(300);

    expect(invalidatedKeys(invalidateSpy)).toEqual([['timeline']]);
  });

  it('refreshes case data sources when evidence hashing completes', () => {
    const { queryClient, invalidateSpy } = createClient();
    const result: Pick<PartialResult, 'kind' | 'freshness'> = { kind: 'evidenceHash', freshness: 'ready' };

    invalidatePartialResultQueries(queryClient, result);
    vi.advanceTimersByTime(300);

    expect(invalidatedKeys(invalidateSpy)).toEqual([['case', 'metrics'], ['case', 'data-sources'], ['reports']]);
  });

  it('does not invalidate deferred partial results', () => {
    const { queryClient, invalidateSpy } = createClient();
    const result: Pick<PartialResult, 'kind' | 'freshness'> = { kind: 'timelineBuckets', freshness: 'deferred' };

    invalidatePartialResultQueries(queryClient, result);
    vi.advanceTimersByTime(600);

    expect(invalidateSpy).not.toHaveBeenCalled();
  });

  it('coalesces high-frequency backend projection events into one invalidation per family', () => {
    const { queryClient, invalidateSpy } = createClient();

    invalidatePartialResultQueries(queryClient, { kind: 'artifactFamily', freshness: 'ready' });
    invalidateEventProjectionQueries(queryClient, 'timeline-updated');
    expect(invalidateSpy).not.toHaveBeenCalled();

    vi.advanceTimersByTime(300);

    expect(invalidatedKeys(invalidateSpy)).toEqual([['artifacts'], ['timeline'], ['capability', 'matrix']]);
  });

  it('refreshes projections when a background job reaches a terminal state', () => {
    const { queryClient, invalidateSpy } = createClient();

    invalidateEventProjectionQueries(queryClient, 'job-completed');
    invalidateEventProjectionQueries(queryClient, 'job-failed');
    invalidateEventProjectionQueries(queryClient, 'job-cancelled');

    const keys = invalidatedKeys(invalidateSpy);
    expect(keys).toHaveLength(33);
    expect(keys.filter((key) => Array.isArray(key) && key[0] === 'analysis')).toHaveLength(3);
    expect(keys.filter((key) => Array.isArray(key) && key[0] === 'jobs')).toHaveLength(0);
    expect(keys.filter((key) => Array.isArray(key) && key[0] === 'artifacts')).toHaveLength(3);
    expect(keys.filter((key) => Array.isArray(key) && key[0] === 'graph')).toHaveLength(3);
    expect(keys.filter((key) => Array.isArray(key) && key[0] === 'capability')).toHaveLength(3);
    expect(keys.filter((key) => Array.isArray(key) && key[0] === 'infrastructure')).toHaveLength(3);
  });

  it('scopes infrastructure invalidation to topology-affecting capabilities and matching caseId', () => {
    const { queryClient, invalidateSpy } = createClient();
    queryClient.setQueryData(['infrastructure', 'graph', 'case-a'], {});
    queryClient.setQueryData(['infrastructure', 'graph', 'case-b'], {});

    invalidateEventProjectionQueries(queryClient, 'capability-status-changed', {
      caseId: 'case-a',
      capability: CapabilityKind.SEARCH,
      state: CapabilityState.READY,
    });
    invalidateEventProjectionQueries(queryClient, 'capability-status-changed', {
      caseId: 'case-a',
      capability: CapabilityKind.TIMELINE,
      state: CapabilityState.READY,
    });
    const nonTopoPredicates = invalidateSpy.mock.calls
      .map(([filters]) => filters?.predicate)
      .filter((predicate): predicate is NonNullable<typeof predicate> => Boolean(predicate));
    for (const predicate of nonTopoPredicates) {
      expect(predicate({ queryKey: ['infrastructure', 'graph', 'case-a'] } as never)).toBe(false);
    }

    invalidateSpy.mockClear();
    invalidateEventProjectionQueries(queryClient, 'capability-status-changed', {
      caseId: 'case-a',
      capability: CapabilityKind.CATALOG,
      state: CapabilityState.READY,
    });
    const topoPredicates = invalidateSpy.mock.calls
      .map(([filters]) => filters?.predicate)
      .filter((predicate): predicate is NonNullable<typeof predicate> => Boolean(predicate));
    expect(
      topoPredicates.some((predicate) => predicate({ queryKey: ['infrastructure', 'graph', 'case-a'] } as never)),
    ).toBe(true);
    expect(
      topoPredicates.some((predicate) => predicate({ queryKey: ['infrastructure', 'graph', 'case-b'] } as never)),
    ).toBe(false);
  });
});
