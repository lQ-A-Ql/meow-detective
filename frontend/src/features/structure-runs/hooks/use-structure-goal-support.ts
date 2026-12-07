import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { listStructureRunEvents } from '@/lib/api/structureRuns';
import { goalSupportRows } from '../goal-diagnostics-model';
import {
  GOAL_EVENT_PAGE_BYTES,
  GOAL_EVENT_PAGE_LIMIT,
  supportPage,
  type GoalEventPosition,
  type GoalMetadataEntry,
  type GoalQueryScope,
  type GoalSupportPage,
} from '../goal-event-page';

export function useStructureGoalSupport(
  scope: GoalQueryScope | undefined,
  selected: GoalMetadataEntry | undefined,
  queryIdentity: string,
) {
  const identity = scope && selected ? JSON.stringify([queryIdentity, selected.key, selected.sequence.toString()]) : '';
  const [navigation, setNavigation] = useState<{ identity: string; positions: GoalEventPosition[]; index: number }>();
  const history =
    navigation?.identity === identity
      ? navigation
      : { identity, positions: selected ? [selected.start] : [], index: 0 };
  const position = history.positions[history.index];
  const query = useQuery({
    queryKey: ['structure-goal-support', identity, position?.cursor ?? null],
    enabled: !!scope && !!selected && !!position,
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    refetchOnReconnect: false,
    queryFn: async ({ signal }): Promise<GoalSupportPage> => {
      if (!scope || !selected || !position) throw new Error('goal support scope is absent');
      let current = position;
      for (;;) {
        const page = await listStructureRunEvents({
          caseId: scope.caseId,
          runId: scope.runId,
          cursor: current.cursor,
          limit: GOAL_EVENT_PAGE_LIMIT,
          pageBytes: GOAL_EVENT_PAGE_BYTES,
        });
        signal.throwIfAborted();
        const result = supportPage(scope, selected, current, page);
        if (result.entries.length || !result.next) return result;
        current = result.next;
      }
    },
    select: (page) => ({ ...page, entries: goalSupportRows(page.entries) }),
  });
  return {
    entries: query.data?.entries ?? [],
    loading: !!identity && query.isPending,
    error: query.error,
    hasNext: !!query.data?.next,
    hasPrevious: history.index > 0,
    previous: () => {
      if (history.index > 0) setNavigation({ ...history, index: history.index - 1 });
    },
    next: () => {
      if (query.data?.next)
        setNavigation({
          identity,
          positions: [...history.positions.slice(0, history.index + 1), query.data.next],
          index: history.index + 1,
        });
    },
  };
}
