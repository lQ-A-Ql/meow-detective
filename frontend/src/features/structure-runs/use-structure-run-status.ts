import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import { getStructureRun, listStructureActivities, listStructureTargets } from '@/lib/api/structureRuns';
import { useCurrentCase } from '@/features/case/hooks';
import { errorMessage } from '@/lib/errors';
import { useStructureRunActions } from './use-structure-run-actions';

export function useStructureRunStatus(runId: string, expanded: boolean) {
  const currentCase = useCurrentCase();
  const caseId = currentCase.data?.id;
  const summary = useQuery({
    queryKey: ['structure-run', caseId, runId],
    queryFn: () => getStructureRun({ runId }),
    enabled: !!caseId,
    retry: false,
    refetchInterval: (query) =>
      query.state.data?.state === 'queued' || query.state.data?.state === 'running' ? 1000 : false,
  });
  const version = summary.data?.queryVersion;
  const actions = useStructureRunActions(caseId, runId, summary.data?.attemptId);
  const targets = useInfiniteQuery({
    queryKey: ['structure-targets', caseId, runId, version],
    initialPageParam: undefined as string | undefined,
    queryFn: ({ pageParam }) => listStructureTargets({ runId, cursor: pageParam, limit: 50, pageBytes: 1024 * 1024 }),
    getNextPageParam: (page) => page.nextCursor,
    enabled: expanded && !!caseId && !!version,
    retry: false,
  });
  const activities = useInfiniteQuery({
    queryKey: ['structure-activities', caseId, runId, version],
    initialPageParam: undefined as string | undefined,
    queryFn: ({ pageParam }) =>
      listStructureActivities({ runId, cursor: pageParam, limit: 50, pageBytes: 1024 * 1024 }),
    getNextPageParam: (page) => page.nextCursor,
    enabled: expanded && !!caseId && !!version,
    retry: false,
  });
  const error = summary.error ?? targets.error ?? activities.error;
  return {
    summary: summary.data,
    loading: summary.isPending,
    errorText: error ? errorMessage(error) : actions.errorText,
    actions,
    targets: targets.data?.pages.flatMap((page) => page.entries) ?? [],
    activities: activities.data?.pages.flatMap((page) => page.entries) ?? [],
    moreTargets: targets.hasNextPage,
    moreActivities: activities.hasNextPage,
    loadingTargets: targets.isFetchingNextPage,
    loadingActivities: activities.isFetchingNextPage,
    loadTargets: () => targets.fetchNextPage(),
    loadActivities: () => activities.fetchNextPage(),
  };
}
