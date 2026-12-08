import { useRef } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { cancelStructureRun, retryStructureRun } from '@/lib/api/structureRuns';
import { errorMessage } from '@/lib/errors';
import type { StructureRunScope } from '@/types/structureRun';

export function useStructureRunActions(caseId: string | undefined, runId: string | undefined, attemptId?: string) {
  const cache = useQueryClient();
  const retryKeys = useRef(new Map<string, string>());
  const refresh = () => {
    cache.invalidateQueries({ queryKey: ['structure-run', caseId, runId] });
    cache.invalidateQueries({ queryKey: ['jobs', 'snapshot', caseId] });
  };
  const cancellation = useMutation({
    mutationFn: (scope: StructureRunScope) => cancelStructureRun({ caseId, runId, scope }),
    onSettled: refresh,
    retry: false,
  });
  const retry = useMutation({
    mutationFn: (scope: StructureRunScope) => {
      const selection = JSON.stringify([caseId, runId, attemptId, scope]);
      let key = retryKeys.current.get(selection);
      if (!key) {
        key = crypto.randomUUID();
        retryKeys.current.clear();
        retryKeys.current.set(selection, key);
      }
      return retryStructureRun({ caseId, runId, scope, clientRequestKey: key });
    },
    onSettled: refresh,
    retry: false,
  });
  const error = cancellation.error ?? retry.error;
  return {
    cancel: () => cancellation.mutate({ scope: { case: 'run', value: {} } }),
    retry: () => retry.mutate({ scope: { case: 'run', value: {} } }),
    retryTarget: (targetId: string) => retry.mutate({ scope: { case: 'targets', value: { targetIds: [targetId] } } }),
    pending: cancellation.isPending || retry.isPending,
    errorText: error ? errorMessage(error) : undefined,
  };
}
