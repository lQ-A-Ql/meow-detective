import { createElement, type ReactNode } from 'react';
import { cleanup, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { afterEach, describe, expect, it } from 'vitest';
import { useStructureRunEvents } from '@/features/structure-runs/use-structure-run-events';
import { eventBus } from '@/lib/events/bus';
import type { StructureRunSignal } from '@/types/structureRunSignal';
import type { StructureRunSummary } from '@/types/structureRun';
import { create } from '@bufbuild/protobuf';
import { RunSummarySchema } from '@/gen/proto/meow/structure/query/v1/query_pb';
import { RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import { summary as projectSummary } from '@/lib/api/structure-codec';

afterEach(cleanup);

describe('structure run notifications', () => {
  it('invalidates the actual query cache only for a later event in its bound case and run', () => {
    const client = new QueryClient();
    const key = ['structure-run', 'case', 'run', 'session'];
    const summary: StructureRunSummary = projectSummary(
      create(RunSummarySchema, {
        reference: { caseId: 'case', runId: 'run', attemptId: 'attempt', state: RunState.RUNNING },
        attemptNumber: 1,
        eventSequence: 5n,
        queryVersion: 'snapshot',
        activityCount: 1n,
        targetCount: 1n,
      }),
    );
    client.setQueryData(key, summary);
    const wrapper = ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client }, children);
    const hook = renderHook(() => useStructureRunEvents('case', 'run', summary), { wrapper });
    const signal: StructureRunSignal = {
      $typeName: 'meow.events.lifecycle.v1.StructureRunChanged',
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
    client.setQueryData(key, { ...summary, eventSequence: 6n });
    publish({ ...signal, sequence: 6n });
    expect(client.getQueryState(key)?.isInvalidated).toBe(false);
    hook.unmount();
    publish({ ...signal, sequence: 7n });
    expect(client.getQueryState(key)?.isInvalidated).toBe(false);
    client.clear();
  });
});
