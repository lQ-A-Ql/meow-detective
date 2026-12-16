import { useEffect, useRef } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { useUiStore } from '@/stores/ui-store';
import { importDataSource } from '@/lib/api/imports';
import type { ImportDataSourceRequest } from '@/types/models';
import { expectJobsSnapshotActivity } from '@/features/jobs';
import { errorMessage } from '@/lib/errors';
import { subscribeToEvent } from '@/lib/events/subscribers';
import { useCurrentCase } from '@/lib/query/case-session';
import { invalidateImportProjectionQueries } from '@/lib/query/cache-invalidation';

export function useImportDataSource() {
  const qc = useQueryClient();
  const pendingOperation = useRef<{ fingerprint: string; key: string } | undefined>(undefined);
  const currentCase = useCurrentCase();
  useEffect(() => {
    pendingOperation.current = undefined;
  }, [currentCase.data?.id]);
  const jobsQueryKey = ['jobs', 'snapshot', currentCase.data?.id ?? null];
  useEffect(() => {
    const clear = () => {
      pendingOperation.current = undefined;
    };
    const unsubscribe = [subscribeToEvent('case-opened', clear), subscribeToEvent('case-closed', clear)];
    return () => unsubscribe.forEach((stop) => stop());
  }, []);
  return useMutation({
    mutationFn: async (request: Omit<ImportDataSourceRequest, 'caseId'>) => {
      const caseId = currentCase.data?.id;
      if (!caseId) throw new Error('An active case is required');
      const normalized = {
        ...request,
        sourcePath: request.sourcePath.trim(),
        ...(request.profile !== undefined ? { profile: request.profile.trim() || undefined } : {}),
      };
      let clientRequestKey = normalized.clientRequestKey;
      if (clientRequestKey === undefined) {
        const fingerprint = JSON.stringify([
          caseId,
          request.platform,
          request.sourceKind ?? 'auto',
          request.sourcePath.trim(),
          request.profile?.trim() || null,
        ]);
        if (pendingOperation.current?.fingerprint !== fingerprint) {
          pendingOperation.current = { fingerprint, key: crypto.randomUUID() };
        }
        clientRequestKey = pendingOperation.current.key;
      } else {
        pendingOperation.current = undefined;
      }
      const result = await importDataSource({ ...normalized, caseId, clientRequestKey });
      if (pendingOperation.current?.key === clientRequestKey) pendingOperation.current = undefined;
      return result;
    },
    onMutate: () => {
      expectJobsSnapshotActivity(qc.getQueryData(jobsQueryKey));
      qc.invalidateQueries({ queryKey: jobsQueryKey });
    },
    onError: (error) => {
      toast.error(errorMessage(error));
    },
    onSuccess: (acceptance) => {
      if (acceptance.preparationFailure) {
        toast.error(acceptance.preparationFailure.message);
        useUiStore.getState().setDrawerOpen(true);
      }
      expectJobsSnapshotActivity();
      invalidateImportProjectionQueries(qc);
      qc.invalidateQueries({ queryKey: jobsQueryKey });
    },
  });
}
