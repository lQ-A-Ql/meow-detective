import { useMemo, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useNavigate } from 'react-router';
import { useCurrentCase, useDataSources } from '@/lib/query/case-session';
import { useFileNavigation } from '@/features/files';
import { getInfrastructureGraph } from '@/lib/api/infrastructure';
import { getLinuxEvidenceSetSummary, listLinuxEvidenceSets } from '@/lib/api/analysis';
import { dataSourceQualifiedName, sourceKindLabel } from '@/lib/data-source-utils';
import { errorMessage } from '@/lib/errors';
import {
  clusterSourceIds,
  clusterGraphView,
  selectedClusterNode,
  clusterNodeForSource,
  networkFactsForNode,
  type ClusterGraphView,
} from '../logic/cluster-workspace';
import type { InfrastructureEvidence } from '@/types/models';
import { useStorageWorkspace } from './use-storage-workspace';
import { useClusterSnapshots } from './use-cluster-snapshots';

export function useClusterWorkspaceModel() {
  const currentCase = useCurrentCase();
  const sources = useDataSources();
  const navigate = useNavigate();
  const [setId, setSetId] = useState('');
  const [view, setView] = useState<ClusterGraphView>('structure');
  const [query, setQuery] = useState('');
  const [status, setStatus] = useState('');
  const [selectedId, setSelectedId] = useState<string>();
  const [zoom, setZoom] = useState(1);
  const caseId = currentCase.data?.id;
  const fileNavigation = useFileNavigation(caseId);
  const sets = useQuery({
    queryKey: ['linux-evidence-sets', caseId ?? null],
    queryFn: () => listLinuxEvidenceSets(caseId!),
    enabled: Boolean(caseId),
  });
  const selectedSetId = sets.data?.find((item) => item.importSetId === setId)?.importSetId;
  const summary = useQuery({
    queryKey: ['linux-evidence-set-summary', caseId ?? null, selectedSetId ?? null],
    queryFn: () => getLinuxEvidenceSetSummary(caseId!, selectedSetId!),
    enabled: Boolean(caseId && selectedSetId),
  });
  const graph = useQuery({
    queryKey: ['infrastructure', 'graph', caseId ?? null],
    queryFn: () => getInfrastructureGraph(caseId!),
    enabled: Boolean(caseId),
  });
  const allSources = useMemo(() => sources.data ?? [], [sources.data]);
  const storage = useStorageWorkspace(caseId, allSources);
  const snapshots = useClusterSnapshots(caseId, allSources);
  const sourceIds = useMemo(() => clusterSourceIds(allSources, summary.data), [allSources, summary.data]);
  const visible = useMemo(
    () => clusterGraphView(graph.data, sourceIds, view, query, status),
    [graph.data, sourceIds, view, query, status],
  );
  const selected = useMemo(
    () =>
      selectedClusterNode(graph.data, visible.nodes.some((node) => node.id === selectedId) ? selectedId : undefined),
    [graph.data, visible.nodes, selectedId],
  );
  const sourceRows = allSources
    .filter((source) => sourceIds.has(source.id))
    .map((source) => ({
      id: source.id,
      name: dataSourceQualifiedName(source),
      kindLabel: sourceKindLabel(source.kind),
      state: source.importState,
      derived: Boolean(source.derivation),
      selected: selected.node?.sourceIds.includes(source.id) ?? false,
    }));
  const nodeNames = new Map((graph.data?.nodes ?? []).map((node) => [node.id, node.name]));
  const evidence = selected.evidence.map((item) => ({
    ...item,
    sourceName: allSources.find((source) => source.id === item.dataSourceId)?.name ?? item.dataSourceId,
  }));
  return {
    storage,
    snapshots,
    hasCase: Boolean(caseId),
    caseName: currentCase.data?.name,
    loading: currentCase.isLoading || graph.isLoading || sets.isLoading || Boolean(selectedSetId && summary.isLoading),
    error: [graph.error, sets.error, summary.error, fileNavigation.errorText]
      .filter(Boolean)
      .map((error) => errorMessage(error))
      .join(' · '),
    sets: sets.data ?? [],
    selectedSetId,
    summary: summary.data,
    selectSet: (id: string) => {
      setSetId(id);
      setSelectedId(undefined);
      setQuery('');
    },
    view,
    setView,
    query,
    setQuery,
    status,
    setStatus,
    selectedId,
    setSelectedId,
    zoom,
    zoomIn: () => setZoom((value) => Math.min(2, value + 0.2)),
    zoomOut: () => setZoom((value) => Math.max(0.4, value - 0.2)),
    resetZoom: () => setZoom(1),
    nodes: visible.nodes,
    edges: visible.edges,
    sourceRows,
    selected: selected.node,
    selectedEdges: selected.edges,
    evidence,
    nodeNames,
    selectedNetworkFacts: networkFactsForNode(selected.node, graph.data?.networkFacts ?? []),
    diagnostics: [...(summary.data?.diagnostics ?? []), ...(graph.data?.networkDiagnostics ?? [])],
    selectSource: (id: string) => setSelectedId(clusterNodeForSource(graph.data?.nodes ?? [], id)?.id),
    openEvidence: (item: InfrastructureEvidence) => {
      if (item.evidenceRef) fileNavigation.jump(item.evidenceRef);
    },
    openTimeline: () =>
      navigate(selectedSetId ? `/timeline?scope=importSet&id=${encodeURIComponent(selectedSetId)}` : '/timeline'),
    refresh: () => {
      if (storage.open) return void storage.refresh();
      if (snapshots.open) return void snapshots.refresh();
      void graph.refetch();
      if (selectedSetId) void summary.refetch();
      void sets.refetch();
      void sources.refetch();
    },
  };
}

export type ClusterWorkspaceModel = ReturnType<typeof useClusterWorkspaceModel>;
