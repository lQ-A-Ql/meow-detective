import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  getTimelineEventById,
  getTimelineEvents,
  getTimelineFacets,
  getTimelineProjectionStatus,
  rebuildTimelineProjection,
  TimelineRequest,
} from '@/lib/api/timeline';
import type { TimelineFacetsRequest } from '@/types/timeline';
import { timelineQueryKeys } from '@/lib/query/cache-invalidation';
import { useCurrentCase } from '@/lib/query/case-session';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { evidenceReferenceKey } from '@/lib/evidence-reference';

function scopeKey(key: readonly unknown[], caseId: string | undefined) {
  return [key[0], caseId ?? null, ...key.slice(1)];
}

export function useTimelineEvents(request?: TimelineRequest) {
  const currentCase = useCurrentCase();
  return useQuery({
    queryKey: scopeKey(timelineQueryKeys.events(request), currentCase.data?.id),
    queryFn: () => getTimelineEvents(currentCase.data!.id, request),
    enabled: currentCase.isSuccess && Boolean(currentCase.data),
  });
}

export function useInfiniteTimelineEvents(
  request?: Omit<TimelineRequest, 'offset' | 'limit' | 'cursor'>,
  pageSize = 200,
) {
  const currentCase = useCurrentCase();
  return useInfiniteQuery({
    queryKey: [
      ...scopeKey(timelineQueryKeys.events({ ...request, limit: pageSize }), currentCase.data?.id),
      'infinite',
    ],
    initialPageParam: undefined as string | undefined,
    queryFn: ({ pageParam }) =>
      getTimelineEvents(currentCase.data!.id, {
        ...request,
        limit: pageSize,
        cursor: pageParam,
      }),
    getNextPageParam: (lastPage) => lastPage.nextCursor,
    enabled: currentCase.isSuccess && Boolean(currentCase.data),
  });
}

export function useTimelineEventById(reference?: EvidenceRef) {
  const currentCase = useCurrentCase();
  return useQuery({
    queryKey: ['timeline', currentCase.data?.id ?? null, 'event-by-id', evidenceReferenceKey(reference)],
    queryFn: () => getTimelineEventById(reference!),
    enabled: currentCase.isSuccess && Boolean(currentCase.data) && Boolean(reference),
    retry: false,
  });
}

export function useTimelineFacets(request?: TimelineFacetsRequest) {
  const currentCase = useCurrentCase();
  return useQuery({
    queryKey: scopeKey(timelineQueryKeys.facets(request), currentCase.data?.id),
    queryFn: () => getTimelineFacets(currentCase.data!.id, request),
    enabled: currentCase.isSuccess && Boolean(currentCase.data),
  });
}

const PROJECTION_STATUS_KEY = ['timeline', 'projection-status'] as const;

export function useTimelineProjectionStatus() {
  const currentCase = useCurrentCase();
  return useQuery({
    queryKey: scopeKey(PROJECTION_STATUS_KEY, currentCase.data?.id),
    queryFn: () => getTimelineProjectionStatus(currentCase.data!.id),
    enabled: currentCase.isSuccess && Boolean(currentCase.data),
    refetchInterval: (query) => (query.state.data?.state === 'building' ? 3000 : false),
  });
}

export function useRebuildTimelineProjection() {
  const currentCase = useCurrentCase();
  const queryClient = useQueryClient();
  const mutation = useMutation({
    mutationFn: (input: { caseId: string; dataSourceId?: string }) =>
      rebuildTimelineProjection(input.caseId, input.dataSourceId),
    onSuccess: async (status, input) => {
      queryClient.setQueryData(scopeKey(PROJECTION_STATUS_KEY, input.caseId), status);
      await queryClient.invalidateQueries({ queryKey: timelineQueryKeys.root });
    },
  });
  return {
    ...mutation,
    mutate: (dataSourceId?: string) => mutation.mutate({ caseId: currentCase.data!.id, dataSourceId }),
    mutateAsync: (dataSourceId?: string) => mutation.mutateAsync({ caseId: currentCase.data!.id, dataSourceId }),
  };
}
