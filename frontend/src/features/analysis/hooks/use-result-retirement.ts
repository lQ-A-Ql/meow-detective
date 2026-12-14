import { useEffect } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { CAPABILITY_MATRIX_QUERY_KEY } from '@/lib/query/cache-invalidation';
import { isApiErrorDto } from '@/lib/errors';

export function useAnalysisResultRetirement(caseId: string | undefined, error: unknown) {
  const queryClient = useQueryClient();
  useEffect(() => {
    if (!caseId || !isApiErrorDto(error) || error.code !== 'ANALYSIS_RESULT_RETIRED') {
      return;
    }
    void queryClient.invalidateQueries({ queryKey: [...CAPABILITY_MATRIX_QUERY_KEY, caseId] });
  }, [caseId, error, queryClient]);
}
