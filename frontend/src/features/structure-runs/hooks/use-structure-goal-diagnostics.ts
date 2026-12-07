import { useInfiniteQuery } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { listStructureRunEvents } from '@/lib/api/structureRuns';
import { goalDiagnosticRows, goalQueryErrorText } from '../goal-diagnostics-model';
import {
  collectGoalMetadata,
  GOAL_EVENT_PAGE_BYTES,
  GOAL_EVENT_PAGE_LIMIT,
  goalScopeKey,
  metadataPage,
  type GoalEventPosition,
  type GoalQueryScope,
} from '../goal-event-page';
import { useStructureGoalSupport } from './use-structure-goal-support';

export function useStructureGoalDiagnostics(scope: GoalQueryScope | undefined, enabled: boolean) {
  const { t } = useTranslation();
  const [generation, setGeneration] = useState(0);
  const [selection, setSelection] = useState<{ scope: string; key: string }>();
  const [visible, setVisible] = useState<{ scope: string; count: number }>();
  const identity = scope ? JSON.stringify([goalScopeKey(scope), generation]) : '';
  const query = useInfiniteQuery({
    queryKey: ['structure-goals', identity],
    enabled: enabled && !!scope,
    initialPageParam: {} as GoalEventPosition,
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    refetchOnReconnect: false,
    queryFn: async ({ pageParam, signal }) => {
      if (!scope) throw new Error('goal query scope is absent');
      const page = await listStructureRunEvents({
        caseId: scope.caseId,
        runId: scope.runId,
        cursor: pageParam.cursor,
        limit: GOAL_EVENT_PAGE_LIMIT,
        pageBytes: GOAL_EVENT_PAGE_BYTES,
      });
      signal.throwIfAborted();
      return metadataPage(scope, pageParam, page);
    },
    getNextPageParam: (page) => page.next,
    select: (data) => {
      const entries = collectGoalMetadata(data.pages);
      return { ...data, entries, rows: goalDiagnosticRows(entries, t) };
    },
  });
  const { hasNextPage, isFetching, error, fetchNextPage } = query;
  useEffect(() => {
    if (enabled && hasNextPage && !isFetching && !error) void fetchNextPage();
  }, [enabled, hasNextPage, isFetching, error, fetchNextPage]);
  const entries = query.data?.entries ?? [];
  const rows = query.data?.rows ?? [];
  const selected = selection?.scope === identity ? entries.find((entry) => entry.key === selection.key) : undefined;
  const support = useStructureGoalSupport(enabled ? scope : undefined, selected, identity);
  const count = visible?.scope === identity ? visible.count : 50;
  const loading = enabled && (query.isPending || query.isFetchingNextPage);
  const complete = !!query.data && !query.hasNextPage && !query.error;
  return {
    model: {
      title: t('structureRun.diagnostics.title'),
      rows: rows.slice(0, count),
      loadingText: loading ? t('structureRun.diagnostics.loading') : undefined,
      emptyText: complete && rows.length === 0 ? t('structureRun.diagnostics.empty') : undefined,
      errorText: goalQueryErrorText(query.error, t),
      supportErrorText: goalQueryErrorText(support.error, t),
      supportLoadingText: support.loading ? t('structureRun.diagnostics.loadingSupport') : undefined,
      supportEmptyText:
        !support.loading && !support.error && support.entries.length === 0
          ? t('structureRun.diagnostics.emptySupport')
          : undefined,
      labels: {
        moreGoals: t('structureRun.diagnostics.moreGoals'),
        support: t('structureRun.diagnostics.support'),
        moreSupport: t('structureRun.diagnostics.moreSupport'),
        previousSupport: t('structureRun.diagnostics.previousSupport'),
        refresh: t('structureRun.diagnostics.refresh'),
        work: t('structureRun.diagnostics.work'),
        evidence: t('structureRun.diagnostics.evidence'),
        noEvidence: t('structureRun.diagnostics.noEvidence'),
      },
    },
    selectedKey: selected?.key,
    support,
    moreGoals: rows.length > count,
    loadMore: () => setVisible({ scope: identity, count: count + 50 }),
    selectSupport: (key: string, open: boolean) =>
      setSelection((current) => {
        if (open) return { scope: identity, key };
        return current?.scope === identity && current.key === key ? undefined : current;
      }),
    reload: () => setGeneration((value) => value + 1),
  };
}
