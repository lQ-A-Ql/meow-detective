import { useInfiniteQuery } from '@tanstack/react-query';
import type { RegistryBrowserClient } from '@/lib/api/registry-browser';
import type { RegistryHiveSession, RegistryKeyMetadata } from '@/types/registryBrowser';
import { REGISTRY_BROWSER_LAYOUT } from '@/design/registry-browser';
import { fileReferenceKey } from '@/lib/evidence-reference';

export function useRegistryValues(
  client: RegistryBrowserClient,
  session?: RegistryHiveSession,
  key?: RegistryKeyMetadata,
  initialCursor?: string,
) {
  return useInfiniteQuery({
    queryKey: [
      'registry-browser',
      'values',
      fileReferenceKey(session?.fileRef),
      session?.sessionId ?? null,
      key?.keyId ?? null,
      initialCursor ?? null,
    ],
    initialPageParam: initialCursor,
    queryFn: ({ pageParam }) =>
      client.listValues({
        caseId: session!.source.caseId,
        sessionId: session!.sessionId,
        keyId: key!.keyId,
        cursor: pageParam,
        limit: REGISTRY_BROWSER_LAYOUT.pageSize,
      }),
    getNextPageParam: (page) => page.nextCursor,
    enabled: Boolean(session && key),
    retry: false,
    refetchOnWindowFocus: false,
  });
}
