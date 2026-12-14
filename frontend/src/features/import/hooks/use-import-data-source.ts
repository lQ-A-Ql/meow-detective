import { useMutation, useQueryClient } from '@tanstack/react-query';
import { importDataSource } from '@/lib/api/imports';
import type { ImportDataSourceRequest } from '@/types/models';
import { expectJobsSnapshotActivity } from '@/features/jobs/hooks';
import { useCurrentCase } from '@/lib/query/case-session';
import { invalidateImportProjectionQueries } from '@/lib/query/cache-invalidation';

export function useImportDataSource() {
  const qc = useQueryClient();
  const currentCase = useCurrentCase();
  const jobsQueryKey = ['jobs', 'snapshot', currentCase.data?.id ?? null];
  return useMutation({
    mutationFn: (request: Omit<ImportDataSourceRequest, 'caseId'>) => {
      const caseId = currentCase.data?.id;
      if (!caseId) throw new Error('An active case is required');
      return importDataSource({
        ...request,
        caseId,
        clientRequestKey: request.clientRequestKey ?? crypto.randomUUID(),
      });
    },
    onMutate: () => {
      expectJobsSnapshotActivity(qc.getQueryData(jobsQueryKey));
      qc.invalidateQueries({ queryKey: jobsQueryKey });
    },
    onSuccess: () => {
      expectJobsSnapshotActivity();
      invalidateImportProjectionQueries(qc);
      qc.invalidateQueries({ queryKey: jobsQueryKey });
    },
  });
}
