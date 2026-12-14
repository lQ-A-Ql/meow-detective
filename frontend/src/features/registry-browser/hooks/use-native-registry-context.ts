import { useCurrentCase, useDataSources } from '@/lib/query/case-session';
import type { RegistryBrowserContext } from '../types';

export function useNativeRegistryContext(dataSourceId?: string): RegistryBrowserContext | undefined {
  const currentCase = useCurrentCase();
  const sources = useDataSources();
  const source = sources.data?.find((item) => item.id === dataSourceId);
  if (!currentCase.data || !source || source.platform !== 'windows' || source.importState !== 'ready') return undefined;
  const revision = source.capture?.source;
  if (
    !revision ||
    revision.caseId !== currentCase.data.id ||
    revision.sourceId !== source.id ||
    revision.revision === 0n ||
    !source.catalogGeneration
  )
    return undefined;
  return {
    caseId: currentCase.data.id,
    dataSourceId: source.id,
    sourceRevision: revision,
    catalogGeneration: source.catalogGeneration,
  };
}
