import type {
  DataSourceSummary,
  InfrastructureGraph,
  InfrastructureGraphNode,
  InfrastructureNetworkFact,
} from '@/types/models';
import { sameFileReference } from '@/lib/evidence-reference';

export type ClusterGraphView = 'structure' | 'network';

export interface ClusterGraphViewOptions {
  showDetails?: boolean;
}

const STRUCTURE_DETAIL_KINDS = new Set([
  'partition',
  'filesystem',
  'pod_log',
  'container_log',
  'audit_log',
  'static_pod_manifest',
  'runtime_metadata',
  'pod_volume',
  'kubelet_config',
  'kubeconfig',
  'cni_config',
  'certificate',
]);

const NETWORK_DETAIL_KINDS = new Set(['kubernetes_endpoint_slice', 'kubernetes_network_policy']);

const CORE_TOPOLOGY_KINDS = new Set([
  'pve',
  'ceph',
  'ceph_cluster',
  'kubernetes',
  'cluster',
  'physical_host',
  'os_instance',
  'virtual_machine',
]);

function isLoopbackOrLinkLocal(node: InfrastructureGraphNode): boolean {
  const lower = node.name.trim().toLocaleLowerCase();
  if (node.kind === 'network_interface') return lower === 'lo';
  if (node.kind === 'ip_address') {
    const ip = lower.split('/')[0];
    return ip.startsWith('127.') || ip === '::1' || ip.startsWith('fe80:') || ip.startsWith('169.254.');
  }
  return false;
}

export function clusterSourceIds(sources: DataSourceSummary[], batchIds?: readonly string[]) {
  return new Set(batchIds ?? sources.map((source) => source.id));
}

export function clusterGraphView(
  graph: InfrastructureGraph | undefined,
  sourceIds: ReadonlySet<string>,
  view: ClusterGraphView,
  query: string,
  status: string,
  options?: ClusterGraphViewOptions,
) {
  const showDetails = options?.showDetails ?? true;
  const normalized = query.trim().toLocaleLowerCase();
  const scopedNodes = (graph?.nodes ?? []).filter((node) => {
    if (!node.sourceIds.some((source) => sourceIds.has(source))) return false;
    if (view === 'network' ? !['network', 'environment'].includes(node.domain) : node.domain === 'network')
      return false;
    if (node.kind === 'evidence_fact' || node.kind === 'source_revision' || node.kind === 'object_version')
      return false;
    const normalizedState = node.status === 'conflicted' ? 'conflict' : node.status;
    if (status && normalizedState !== status && node.confidence !== status) return false;
    return (
      !normalized ||
      [node.name, node.kind, node.id, ...node.sourceIds].some((value) => value.toLocaleLowerCase().includes(normalized))
    );
  });
  const scopedIds = new Set(scopedNodes.map((node) => node.id));
  const scopedEdges = (graph?.edges ?? []).filter(
    (edge) => scopedIds.has(edge.sourceId) && scopedIds.has(edge.targetId),
  );
  if (showDetails || normalized || status === 'missing') {
    return { nodes: scopedNodes, edges: scopedEdges, hiddenDetailCount: 0 };
  }
  const degree = new Map<string, number>();
  for (const edge of scopedEdges) {
    degree.set(edge.sourceId, (degree.get(edge.sourceId) ?? 0) + 1);
    degree.set(edge.targetId, (degree.get(edge.targetId) ?? 0) + 1);
  }
  const nodes = scopedNodes.filter((node) => {
    const nodeDegree = degree.get(node.id) ?? 0;
    if (view === 'structure') {
      if (STRUCTURE_DETAIL_KINDS.has(node.kind)) return false;
      if (node.domain === 'analysis' && STRUCTURE_DETAIL_KINDS.has(node.kind)) return false;
      if (node.kind === 'storage_object' && nodeDegree === 0) return false;
      return true;
    }
    if (node.status === 'missing') return false;
    if (isLoopbackOrLinkLocal(node)) return false;
    if (NETWORK_DETAIL_KINDS.has(node.kind)) return false;
    if (nodeDegree === 0 && !CORE_TOPOLOGY_KINDS.has(node.kind)) return false;
    return true;
  });
  const ids = new Set(nodes.map((node) => node.id));
  return {
    nodes,
    edges: scopedEdges.filter((edge) => ids.has(edge.sourceId) && ids.has(edge.targetId)),
    hiddenDetailCount: scopedNodes.length - nodes.length,
  };
}

export function selectedClusterNode(graph: InfrastructureGraph | undefined, selectedId?: string) {
  const node = graph?.nodes.find((node) => node.id === selectedId);
  const edges = node
    ? (graph?.edges ?? []).filter((edge) => edge.sourceId === node.id || edge.targetId === node.id)
    : [];
  const evidence = node ? [...node.evidence] : [];
  for (const edge of edges) {
    for (const item of edge.evidence) {
      if (
        !evidence.some(
          (previous) =>
            previous.dataSourceId === item.dataSourceId &&
            previous.sourcePath === item.sourcePath &&
            previous.lineNumber === item.lineNumber &&
            previous.parser === item.parser &&
            previous.assertionKind === item.assertionKind &&
            (previous.evidenceRef && item.evidenceRef
              ? sameFileReference(previous.evidenceRef, item.evidenceRef)
              : previous.evidenceRef === item.evidenceRef),
        )
      )
        evidence.push(item);
    }
  }
  return { node, edges, evidence };
}

export function clusterNodeForSource(nodes: InfrastructureGraphNode[], id: string) {
  return nodes.find((node) => node.id === `data-source:${id}`) ?? nodes.find((node) => node.sourceIds.includes(id));
}

export function networkFactsForNode(node: InfrastructureGraphNode | undefined, facts: InfrastructureNetworkFact[]) {
  if (!node) return [];
  return facts.filter(
    (fact) =>
      node.sourceIds.includes(fact.dataSourceId) &&
      (fact.subject === node.name ||
        fact.environmentObjectId === node.id ||
        (node.kind === 'cni_network' &&
          node.evidence.some(
            (evidence) => evidence.evidenceRef && sameFileReference(evidence.evidenceRef, fact.evidenceRef),
          ))),
  );
}
