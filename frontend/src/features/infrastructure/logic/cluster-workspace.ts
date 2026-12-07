import type {
  DataSourceSummary,
  InfrastructureGraph,
  InfrastructureGraphNode,
  InfrastructureNetworkFact,
  LinuxEvidenceSetSummary,
} from '@/types/models';
import { sameFileReference } from '@/lib/evidence-reference';

export type ClusterGraphView = 'structure' | 'network';

export function clusterSourceIds(sources: DataSourceSummary[], summary?: LinuxEvidenceSetSummary) {
  if (!summary) return new Set(sources.map((source) => source.id));
  const ids = new Set(summary.members.flatMap((member) => (member.dataSourceId ? [member.dataSourceId] : [])));
  for (const source of summary.derivedSources) ids.add(source.dataSourceId);
  return ids;
}

export function clusterGraphView(
  graph: InfrastructureGraph | undefined,
  sourceIds: ReadonlySet<string>,
  view: ClusterGraphView,
  query: string,
  status: string,
) {
  const normalized = query.trim().toLocaleLowerCase();
  const nodes = (graph?.nodes ?? []).filter((node) => {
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
  const ids = new Set(nodes.map((node) => node.id));
  return {
    nodes,
    edges: (graph?.edges ?? []).filter((edge) => ids.has(edge.sourceId) && ids.has(edge.targetId)),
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
