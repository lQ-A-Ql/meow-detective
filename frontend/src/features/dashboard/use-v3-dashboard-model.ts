import { useCallback, useMemo } from 'react';
import { useCaseOverviewSnapshot } from '@/features/analysis';
import { useCurrentCase } from '@/lib/query/case-session';
import { useGraphSnapshot } from '@/features/graph';

/** Owns V3 dashboard queries and refresh orchestration. */
export function useV3DashboardModel() {
  const currentCase = useCurrentCase();
  const graph = useGraphSnapshot(currentCase.data?.id ?? '');
  const overview = useCaseOverviewSnapshot();
  const refresh = useCallback(async () => {
    await Promise.all([graph.refetch(), overview.refetch()]);
  }, [graph, overview]);
  const loading = currentCase.isLoading;
  const refreshing = currentCase.isLoading || graph.isFetching || overview.isFetching;
  const error = useMemo(
    () => currentCase.error ?? graph.error ?? overview.error,
    [currentCase.error, graph.error, overview.error],
  );

  return {
    currentCaseIsSuccess: currentCase.isSuccess,
    error,
    graph,
    hasCase: Boolean(currentCase.data),
    loading,
    overview,
    refresh,
    refreshing,
  };
}

export type V3DashboardModel = ReturnType<typeof useV3DashboardModel>;
