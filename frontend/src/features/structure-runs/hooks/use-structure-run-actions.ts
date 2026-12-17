import { useRef } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { cancelStructureRun, retryStructureRun } from '@/lib/api/structureRuns';
import { errorMessage } from '@/lib/errors';
import type { StructureRunScope } from '@/types/structureRun';

type RetryOperation = 'execution' | 'publication' | 'regeneration';

export function useStructureRunActions(
  caseId: string | undefined,
  runId: string | undefined,
  attemptId?: string,
  operationKind: 'execution' | 'publication' = 'execution',
) {
  const cache = useQueryClient();
  const retryKeys = useRef(new Map<RetryOperation, { selection: string; key: string }>());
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
    mutationFn: ({ scope, kind }: { scope: StructureRunScope; kind: RetryOperation }) => {
      if (kind === 'regeneration' && !attemptId) throw new Error('Missing attempt for regeneration');
      const selection = JSON.stringify([caseId, runId, attemptId, kind, scope]);
      let operation = retryKeys.current.get(kind);
      if (operation?.selection !== selection) {
        operation = { selection, key: crypto.randomUUID() };
        retryKeys.current.set(kind, operation);
      }
      const key = operation.key;
      return retryStructureRun({
        caseId,
        runId,
        scope,
        clientRequestKey: key,
        ...(kind === 'regeneration' ? { regenerateAttemptId: attemptId } : {}),
      });
    },
    onSettled: refresh,
    retry: false,
  });
  const error = cancellation.error ?? retry.error;
  return {
    cancel: () => cancellation.mutate({ scope: { case: 'run', value: {} } }),
    retry: () => retry.mutate({ kind: operationKind, scope: { scope: { case: 'run', value: {} } } }),
    regenerate: () => retry.mutate({ kind: 'regeneration', scope: { scope: { case: 'run', value: {} } } }),
    retryTarget: (targetId: string) =>
      retry.mutate({ kind: 'execution', scope: { scope: { case: 'targets', value: { targetIds: [targetId] } } } }),
    pending: cancellation.isPending || retry.isPending,
    errorText: error ? errorMessage(error) : undefined,
  };
}
