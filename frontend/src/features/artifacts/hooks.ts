import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import {
  getArtifactById,
  getArtifactFamilies,
  getArtifactRowsPage,
  getArtifactFamilyCounts,
} from '@/lib/api/artifacts';
import { useCurrentCase } from '@/lib/query/case-session';
import { PROJECTION_QUERY_OPTIONS } from '@/lib/query/query-options';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { evidenceReferenceKey } from '@/lib/evidence-reference';

function scopeKey(key: readonly unknown[], caseId: string | undefined) {
  return [key[0], caseId ?? null, ...key.slice(1)];
}

export function useArtifactFamilies() {
  const currentCase = useCurrentCase();
  return useQuery({
    queryKey: scopeKey(['artifacts', 'families'], currentCase.data?.id),
    queryFn: () => getArtifactFamilies(currentCase.data!.id),
    enabled: currentCase.isSuccess && Boolean(currentCase.data),
    retry: false,
    ...PROJECTION_QUERY_OPTIONS,
  });
}

export function useArtifactFamilyCounts() {
  const currentCase = useCurrentCase();
  return useQuery({
    queryKey: scopeKey(['artifacts', 'counts'], currentCase.data?.id),
    queryFn: () => getArtifactFamilyCounts(currentCase.data!.id),
    enabled: currentCase.isSuccess && Boolean(currentCase.data),
    retry: false,
    ...PROJECTION_QUERY_OPTIONS,
  });
}

export function useInfiniteArtifactRows(family: string, pageSize = 200) {
  const currentCase = useCurrentCase();
  return useInfiniteQuery({
    queryKey: scopeKey(['artifacts', 'rows', 'infinite', family, pageSize], currentCase.data?.id),
    initialPageParam: undefined as string | undefined,
    queryFn: ({ pageParam }) => getArtifactRowsPage(currentCase.data!.id, family, pageParam, pageSize),
    getNextPageParam: (lastPage) => lastPage.nextCursor,
    enabled: currentCase.isSuccess && Boolean(currentCase.data),
  });
}

export function useArtifactById(reference?: EvidenceRef) {
  const currentCase = useCurrentCase();
  return useQuery({
    queryKey: scopeKey(['artifacts', 'by-id', evidenceReferenceKey(reference)], currentCase.data?.id),
    queryFn: () => getArtifactById(reference!),
    enabled: currentCase.isSuccess && Boolean(currentCase.data) && Boolean(reference),
    retry: false,
  });
}
