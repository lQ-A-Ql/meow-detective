import { createElement, type ReactNode } from 'react';
import { cleanup, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { afterEach, describe, expect, it } from 'vitest';
import { useStructureRunEvents } from '@/features/structure-runs/use-structure-run-events';
import { eventBus } from '@/lib/events/bus';
import type { StructureRunSignal } from '@/types/structureRunSignal';
import type { StructureRunSummary } from '@/types/structureRun';

afterEach(cleanup);

describe('structure run notifications', () => {
  it('invalidates the actual query cache only for a later event in its bound case and run', () => {
    const client = new QueryClient();
    const key = ['structure-run', 'case', 'run', 'session'];
    const summary: StructureRunSummary = {
      runId: 'run',
      attemptId: 'attempt',
      attemptNumber: 1,
      eventSequence: '5',
      queryVersion: 'snapshot',
      state: 'running',
      activityCount: '1',
      targetCount: '1',
    };
    client.setQueryData(key, summary);
    const wrapper = ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client }, children);
    const hook = renderHook(() => useStructureRunEvents('case', 'run', summary), { wrapper });
    const signal: StructureRunSignal = {
      caseId: 'case',
      runId: 'run',
      attemptId: 'attempt',
      attemptNumber: 1,
      sequence: 5n,
      scope: { kind: 'target', targetId: 'target' },
    };
    const publish = (payload: StructureRunSignal) =>
      eventBus.publishEvent({
        eventId: payload.sequence.toString(),
        topic: 'structure-run-changed',
        ts: '2026-12-02T00:00:00Z',
        payload,
      });
    publish(signal);
    expect(client.getQueryState(key)?.isInvalidated).toBe(false);
    publish({ ...signal, caseId: 'foreign', sequence: 6n });
    expect(client.getQueryState(key)?.isInvalidated).toBe(false);
    publish({ ...signal, sequence: 6n });
    expect(client.getQueryState(key)?.isInvalidated).toBe(true);
    client.setQueryData(key, { ...summary, eventSequence: '6' });
    publish({ ...signal, sequence: 6n });
    expect(client.getQueryState(key)?.isInvalidated).toBe(false);
    hook.unmount();
    publish({ ...signal, sequence: 7n });
    expect(client.getQueryState(key)?.isInvalidated).toBe(false);
    client.clear();
  });
});
