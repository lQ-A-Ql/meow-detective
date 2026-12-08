import { useEffect, useMemo } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { subscribeToEvent } from '@/lib/events/subscribers';
import type { StructureRunSummary } from '@/types/structureRun';
import type { StructureRunSignal } from '@/types/structureRunSignal';
import { StructureRunEventOrder } from './run-event-order';

export function useStructureRunEvents(
  caseId: string | undefined,
  runId: string | undefined,
  summary?: StructureRunSummary,
) {
  const cache = useQueryClient();
  const order = useMemo(
    () => (caseId && runId ? new StructureRunEventOrder(caseId, runId) : undefined),
    [caseId, runId],
  );
  useEffect(() => {
    if (summary) order?.snapshot(summary);
  }, [order, summary]);
  useEffect(() => {
    if (!order) return;
    const unsubscribe = subscribeToEvent<StructureRunSignal>('structure-run-changed', ({ payload }) => {
      if (!order.accept(payload)) return;
      void cache.invalidateQueries({ queryKey: ['structure-run', caseId, runId] });
      void cache.invalidateQueries({ queryKey: ['jobs', 'snapshot', caseId] });
    });
    return () => {
      unsubscribe();
    };
  }, [cache, caseId, order, runId]);
}
