import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { getStructureRun, listStructureActivities, listStructureTargets } from '@/lib/api/structureRuns';
import { useCurrentCase } from '@/lib/query/case-session';
import { errorMessage } from '@/lib/errors';
import { useStructureRunActions } from './use-structure-run-actions';
import { useStructureGoalDiagnostics } from './use-structure-goal-diagnostics';
import { useStructureQueryEpoch } from '../use-structure-query-epoch';
import { mergeStructureRunSummary } from '../run-event-order';
import { useStructureRunEvents } from '../use-structure-run-events';
import { useStructureTargetLineage } from './use-structure-target-lineage';
import { structureResultPage, type StructureResultPosition } from '../structure-result-page';
import { LineagePageError } from '../lineage-page';

export function useStructureRunStatus(runId: string | undefined, expanded: boolean) {
  const { t } = useTranslation();
  const [resultGeneration, setResultGeneration] = useState(0);
  const currentCase = useCurrentCase();
  const caseId = currentCase.data?.id;
  const epoch = useStructureQueryEpoch();
  const sessionVersion = JSON.stringify([epoch, currentCase.dataUpdatedAt]);
  const summary = useQuery({
    queryKey: ['structure-run', caseId, runId, sessionVersion],
    queryFn: () => getStructureRun({ caseId, runId }),
    enabled: !!caseId && !!runId,
    retry: false,
    structuralSharing: mergeStructureRunSummary,
    refetchOnWindowFocus: true,
    refetchOnReconnect: true,
    refetchInterval: (query) =>
      query.state.data?.state === 'queued' || query.state.data?.state === 'running' ? 1000 : false,
  });
  useStructureRunEvents(caseId, runId, summary.data);
  const version = summary.data?.queryVersion;
  const retryKind =
    summary.data?.state === 'succeeded' &&
    summary.data.recoveryFailure?.stage === 'publication' &&
    summary.data.recoveryFailure.retryable
      ? 'publication'
      : 'execution';
  const actions = useStructureRunActions(caseId, runId, summary.data?.attemptId, retryKind);
  const queryScope =
    caseId && runId && summary.data
      ? {
          caseId,
          runId,
          attemptId: summary.data.attemptId,
          queryVersion: summary.data.queryVersion,
          sessionVersion: JSON.stringify([sessionVersion, resultGeneration]),
        }
      : undefined;
  const goals = useStructureGoalDiagnostics(queryScope, expanded);
  const targets = useInfiniteQuery({
    queryKey: ['structure-targets', caseId, runId, sessionVersion, version, resultGeneration],
    initialPageParam: {} as StructureResultPosition,
    queryFn: async ({ pageParam, signal }) => {
      const page = await listStructureTargets({
        caseId,
        runId,
        cursor: pageParam.cursor,
        limit: 50,
        pageBytes: 1024 * 1024,
      });
      signal.throwIfAborted();
      return structureResultPage(runId!, summary.data!.attemptId, pageParam, page);
    },
    getNextPageParam: (page) => page.nextPosition,
    enabled: expanded && !!caseId && !!runId && !!version,
    retry: false,
  });
  const activities = useInfiniteQuery({
    queryKey: ['structure-activities', caseId, runId, sessionVersion, version, resultGeneration],
    initialPageParam: {} as StructureResultPosition,
    queryFn: async ({ pageParam, signal }) => {
      const page = await listStructureActivities({
        caseId,
        runId,
        cursor: pageParam.cursor,
        limit: 50,
        pageBytes: 1024 * 1024,
      });
      signal.throwIfAborted();
      return structureResultPage(runId!, summary.data!.attemptId, pageParam, page);
    },
    getNextPageParam: (page) => page.nextPosition,
    enabled: expanded && !!caseId && !!runId && !!version,
    retry: false,
  });
  const error = summary.error ?? targets.error ?? activities.error;
  const targetEntries = targets.data?.pages.flatMap((page) => page.entries) ?? [];
  const lineage = useStructureTargetLineage(queryScope, targetEntries, expanded);
  return {
    summary: summary.data,
    loading: summary.isPending,
    errorText:
      error instanceof LineagePageError
        ? t('structureRun.pageExpired')
        : error
          ? errorMessage(error)
          : actions.errorText,
    reloadResults: () => {
      setResultGeneration((value) => value + 1);
      void summary.refetch();
    },
    actions,
    goals,
    lineage,
    targets: targetEntries,
    activities: activities.data?.pages.flatMap((page) => page.entries) ?? [],
    moreTargets: targets.hasNextPage,
    moreActivities: activities.hasNextPage,
    loadingTargets: targets.isFetchingNextPage,
    loadingActivities: activities.isFetchingNextPage,
    loadTargets: () => targets.fetchNextPage(),
    loadActivities: () => activities.fetchNextPage(),
  };
}
