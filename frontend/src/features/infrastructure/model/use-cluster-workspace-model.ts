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
import { useStorageDependencies } from './use-storage-dependencies';

export function useClusterWorkspaceModel() {
  const currentCase = useCurrentCase();
  const sources = useDataSources();
  const navigate = useNavigate();
  const [panel, setPanel] = useState<'graph' | 'storage' | 'dependencies' | 'snapshots'>('graph');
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
    enabled: Boolean(caseId) && panel === 'graph',
  });
  const selectedSetId = sets.data?.find((item) => item.importSetId === setId)?.importSetId;
  const summary = useQuery({
    queryKey: ['linux-evidence-set-summary', caseId ?? null, selectedSetId ?? null],
    queryFn: () => getLinuxEvidenceSetSummary(caseId!, selectedSetId!),
    enabled: Boolean(caseId && selectedSetId) && panel === 'graph',
  });
  const graph = useQuery({
    queryKey: ['infrastructure', 'graph', caseId ?? null],
    queryFn: () => getInfrastructureGraph(caseId!),
    enabled: Boolean(caseId) && panel === 'graph',
  });
  const allSources = useMemo(() => sources.data ?? [], [sources.data]);
  const sourceNames = useMemo(
    () => new Map(allSources.map((source) => [source.id, dataSourceQualifiedName(source)])),
    [allSources],
  );
  const storage = useStorageWorkspace(caseId, allSources, sourceNames, panel === 'storage');
  const trace = useStorageDependencies(caseId, allSources, sourceNames, panel === 'dependencies');
  const snapshots = useClusterSnapshots(caseId, panel === 'snapshots');
  const activeGraph = panel === 'graph' ? graph.data : undefined;
  const sourceIds = useMemo(() => clusterSourceIds(allSources, summary.data), [allSources, summary.data]);
  const visible = useMemo(
    () => clusterGraphView(activeGraph, sourceIds, view, query, status),
    [activeGraph, sourceIds, view, query, status],
  );
  const selected = useMemo(
    () =>
      selectedClusterNode(activeGraph, visible.nodes.some((node) => node.id === selectedId) ? selectedId : undefined),
    [activeGraph, visible.nodes, selectedId],
  );
  const sourceRows = useMemo(
    () =>
      allSources
        .filter((source) => sourceIds.has(source.id))
        .map((source) => ({
          id: source.id,
          name: sourceNames.get(source.id)!,
          kindLabel: sourceKindLabel(source.kind),
          selected: selected.node?.sourceIds.includes(source.id) ?? false,
        })),
    [allSources, sourceIds, sourceNames, selected.node],
  );
  const nodeNames = useMemo(() => new Map(activeGraph?.nodes.map((node) => [node.id, node.name])), [activeGraph]);
  const evidence = selected.evidence.map((item) => ({
    ...item,
    sourceName: sourceNames.get(item.dataSourceId) ?? item.dataSourceId,
  }));
  return {
    panel,
    selectPanel: (value: string) => {
      if (value === 'graph' || value === 'storage' || value === 'snapshots' || value === 'dependencies')
        setPanel(value);
    },
    trace,
    storage: {
      ...storage,
      names: sourceNames,
      traceSource: (id: string, revision: bigint) => {
        trace.select(id, revision);
        setPanel('dependencies');
      },
      available: trace.available,
    },
    snapshots: {
      ...snapshots,
      names: sourceNames,
      openStorage: (id: string) => {
        storage.openVersion(id);
        setPanel('storage');
      },
    },
    hasCase: Boolean(caseId),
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
    selectedNetworkFacts: networkFactsForNode(selected.node, activeGraph?.networkFacts ?? []),
    diagnostics: [...(summary.data?.diagnostics ?? []), ...(activeGraph?.networkDiagnostics ?? [])],
    selectSource: (id: string) => setSelectedId(clusterNodeForSource(activeGraph?.nodes ?? [], id)?.id),
    openEvidence: (item: InfrastructureEvidence) => {
      if (item.evidenceRef) fileNavigation.jump(item.evidenceRef);
    },
    openTimeline: () =>
      navigate(
        panel === 'graph' && selectedSetId
          ? `/timeline?scope=importSet&id=${encodeURIComponent(selectedSetId)}`
          : '/timeline',
      ),
    refresh: () => {
      void sources.refetch();
      if (panel === 'storage') return void storage.refresh();
      if (panel === 'dependencies') return trace.refresh();
      if (panel === 'snapshots') return void snapshots.refresh();
      void graph.refetch();
      if (selectedSetId) void summary.refetch();
      void sets.refetch();
    },
  };
}

export type ClusterWorkspaceModel = ReturnType<typeof useClusterWorkspaceModel>;
