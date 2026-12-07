import { useQuery } from '@tanstack/react-query';
import type { RegistryBrowserClient } from '@/lib/api/registry-browser';
import type { RegistryHiveSession, RegistryKeyMetadata, RegistryValueMetadata } from '@/types/registryBrowser';
import { REGISTRY_BROWSER_LAYOUT } from '@/design/registry-browser';
import { fileReferenceKey } from '@/lib/evidence-reference';

export function useRegistryValueRange(
  client: RegistryBrowserClient,
  session: RegistryHiveSession | undefined,
  key: RegistryKeyMetadata | undefined,
  value: RegistryValueMetadata | undefined,
  offset: bigint,
) {
  return useQuery({
    queryKey: [
      'registry-browser',
      'range',
      fileReferenceKey(session?.fileRef),
      session?.sessionId ?? null,
      key?.keyId ?? null,
      value?.valueId ?? null,
      offset.toString(),
    ],
    queryFn: () =>
      client.readValueRange({
        caseId: session!.source.caseId,
        sessionId: session!.sessionId,
        keyId: key!.keyId,
        valueId: value!.valueId,
        offset,
        length: REGISTRY_BROWSER_LAYOUT.valueRangeBytes,
      }),
    enabled: Boolean(session && key && value),
    retry: false,
    refetchOnWindowFocus: false,
  });
}
