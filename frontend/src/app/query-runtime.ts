import { QueryClient } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import { subscribeToEvent } from '@/lib/events/subscribers';
import { subscribeToJobSnapshotEvents } from '@/features/jobs';
import {
  PROJECTION_EVENT_TOPICS,
  invalidateEventProjectionQueries,
  invalidatePartialResultQueries,
} from '@/lib/query/cache-invalidation';
import type { CapabilityEventPayload, PartialResult } from '@/types/models';

function subscribeToProjectionInvalidations(queryClient: QueryClient) {
  const unsubscribeJobs = subscribeToJobSnapshotEvents(queryClient);
  const unsubs = PROJECTION_EVENT_TOPICS.map((topic) =>
    subscribeToEvent<CapabilityEventPayload>(topic, (event) => {
      invalidateEventProjectionQueries(queryClient, topic, event.payload);
    }),
  );
  unsubs.push(
    subscribeToEvent<PartialResult>('import-partial-result', (event) => {
      invalidatePartialResultQueries(queryClient, event.payload);
    }),
  );
  return () => {
    unsubscribeJobs();
    unsubs.forEach((unsubscribe) => unsubscribe());
  };
}

export function useWorkbenchQueryClient() {
  const [queryClient] = useState(
    () =>
      new QueryClient({
        defaultOptions: {
          queries: { staleTime: 30_000, refetchOnWindowFocus: false },
        },
      }),
  );
  useEffect(() => subscribeToProjectionInvalidations(queryClient), [queryClient]);
  return queryClient;
}
