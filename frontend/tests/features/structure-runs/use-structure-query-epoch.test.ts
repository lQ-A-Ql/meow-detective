import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { eventBus } from '@/lib/events/bus';
import { useStructureQueryEpoch } from '@/features/structure-runs/use-structure-query-epoch';

afterEach(cleanup);

describe('structure query session invalidation', () => {
  it('changes the query epoch for case lifecycle and reconnect events', () => {
    const { result } = renderHook(useStructureQueryEpoch);
    expect(result.current).toBe(0);
    act(() =>
      eventBus.publishEvent({
        eventId: 'closed',
        topic: 'case-closed',
        ts: '2026-12-02T00:00:00Z',
        payload: {},
      }),
    );
    expect(result.current).toBe(1);
    act(() =>
      eventBus.publishEvent({
        eventId: 'opened',
        topic: 'case-opened',
        ts: '2026-12-02T00:00:01Z',
        payload: {},
      }),
    );
    expect(result.current).toBe(2);
    act(() => window.dispatchEvent(new Event('online')));
    expect(result.current).toBe(3);
    act(() => window.dispatchEvent(new Event('focus')));
    expect(result.current).toBe(4);
    act(() => window.dispatchEvent(new Event('structure-events-ready')));
    expect(result.current).toBe(5);
  });

  it('releases subscriptions when the view unmounts', () => {
    const first = renderHook(useStructureQueryEpoch);
    first.unmount();
    act(() => window.dispatchEvent(new Event('online')));
    const second = renderHook(useStructureQueryEpoch);
    expect(second.result.current).toBe(0);
  });
});
