import { useQuery } from '@tanstack/react-query';
import { getGraphSnapshot, getNodeNeighborhood, getProvenanceChain, queryGraph } from '@/lib/api/graph';
import { PROJECTION_QUERY_OPTIONS } from '@/lib/query/query-options';
import type { GraphQuery } from '@/types/models';

export function useGraphSnapshot(caseId: string) {
  return useQuery({
    queryKey: ['graph', 'snapshot', caseId],
    queryFn: () => getGraphSnapshot(caseId),
    enabled: Boolean(caseId),
    retry: false,
    ...PROJECTION_QUERY_OPTIONS,
  });
}

export function useGraphQuery(query: GraphQuery, caseId?: string) {
  return useQuery({
    queryKey: ['graph', 'query', caseId ?? null, query],
    queryFn: () => queryGraph(caseId!, query),
    enabled: Boolean(caseId) && query.startIds.length > 0,
    retry: false,
  });
}

export function useNodeNeighborhood(nodeId: string, depth: number = 1, caseId?: string) {
  return useQuery({
    queryKey: ['graph', 'neighborhood', caseId ?? null, nodeId, depth],
    queryFn: () => getNodeNeighborhood(caseId!, nodeId, depth),
    enabled: Boolean(caseId) && Boolean(nodeId),
    retry: false,
  });
}

export function useProvenanceChain(edgeId?: string, caseId?: string) {
  return useQuery({
    queryKey: ['graph', 'provenance', caseId ?? null, edgeId ?? ''],
    queryFn: () => getProvenanceChain(caseId!, edgeId!),
    enabled: Boolean(caseId) && Boolean(edgeId),
    retry: false,
  });
}
