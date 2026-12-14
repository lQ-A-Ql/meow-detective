import { useQuery } from '@tanstack/react-query';
import { getCurrentCase, getDataSources } from '@/lib/api/case';
import type { CaseSummary } from '@/types/models';

export function requireActiveCaseId(current: CaseSummary | null | undefined): string {
  if (!current) throw new Error('An active case is required');
  return current.id;
}

export function useCurrentCase() {
  return useQuery({ queryKey: ['case', 'current'], queryFn: getCurrentCase, retry: false });
}

export function useDataSources() {
  const currentCase = useCurrentCase();
  return useQuery({
    queryKey: ['case', 'data-sources', currentCase.data?.id ?? null],
    queryFn: () => getDataSources(requireActiveCaseId(currentCase.data)),
    enabled: currentCase.isSuccess && Boolean(currentCase.data),
  });
}
