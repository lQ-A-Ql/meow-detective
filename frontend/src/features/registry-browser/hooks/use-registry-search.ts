import { useState } from 'react';
import { useEvidenceTask } from '@/features/jobs/hooks/use-evidence-task';
import type { RegistryHiveSession } from '@/types/registryBrowser';
import { create } from '@bufbuild/protobuf';
import { RegistrySearchRequestSchema } from '@/gen/proto/meow/registry/search/v1/search_pb';
import { RegistryOverlaySource } from '@/gen/proto/meow/registry/search/v1/search_pb';
export function useRegistrySearch(session?: RegistryHiveSession) {
  const [query, setQuery] = useState('');
  const task = useEvidenceTask(session?.source.caseId, `registry:${session?.sessionId}`);
  const result = task.task?.result?.kind === 'registrySearch' ? task.task.result.result : undefined;
  const overlay = (value: RegistryOverlaySource): 'base' | 'recovered' | 'merged' => {
    if (value === RegistryOverlaySource.BASE) return 'base';
    if (value === RegistryOverlaySource.RECOVERED) return 'recovered';
    if (value === RegistryOverlaySource.MERGED) return 'merged';
    throw new Error('Registry search overlay source is invalid');
  };
  const page = result
    ? {
        ...result,
        hits: result.hits.map((hit) => ({
          ...hit,
          overlaySource: overlay(hit.overlaySource),
          dataOverlaySource: overlay(hit.dataOverlaySource),
        })),
      }
    : undefined;
  return {
    ...task,
    query,
    setQuery,
    page,
    run: () => {
      if (session?.fileRef && query.trim()) {
        task.start({
          kind: 'registrySearch',
          request: create(RegistrySearchRequestSchema, {
            fileRef: session.fileRef,
            sessionId: session.sessionId,
            query: query.trim(),
          }),
        });
      }
    },
  };
}
