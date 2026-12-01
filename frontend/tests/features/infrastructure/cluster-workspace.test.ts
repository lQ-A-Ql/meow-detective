import { describe, expect, it } from 'vitest';
import {
  clusterSourceIds,
  clusterGraphView,
  selectedClusterNode,
} from '@/features/infrastructure/logic/cluster-workspace';
import type {
  DataSourceSummary,
  InfrastructureGraph,
  InfrastructureGraphNode,
  LinuxEvidenceSetSummary,
} from '@/types/models';

const source = (id: string, parents: string[] = []): DataSourceSummary => ({
  id,
  name: id,
  kind: parents.length ? 'lvm_logical_volume' : 'raw',
  platform: 'linux',
  sourcePath: id,
  importedAt: '2026-12-01T00:00:00Z',
  derivation: parents.length
    ? {
        relationKind: 'lvm_logical_volume',
        parents: parents.map((id) => ({ dataSourceId: id, name: id, kind: 'raw', revision: 1 })),
      }
    : undefined,
});

const node = (id: string, domain: InfrastructureGraphNode['domain'], sourceId: string): InfrastructureGraphNode => ({
  id,
  domain,
  name: id,
  kind: domain === 'network' ? 'network_interface' : 'os_instance',
  sourceIds: [sourceId],
  evidence: [],
  status: 'observed',
  confidence: 'candidate',
  provenanceJson: '{}',
});

const graph: InfrastructureGraph = {
  nodes: [node('host', 'environment', 'a'), node('interface', 'network', 'a'), node('foreign', 'network', 'b')],
  edges: [
    {
      sourceId: 'host',
      targetId: 'interface',
      relationKind: 'contains',
      confidence: 'observed',
      provenanceJson: '{}',
      evidence: [
        {
          dataSourceId: 'a',
          fileId: 'network-file',
          sourcePath: '/etc/network/interfaces',
          lineNumber: 3,
          parser: 'linux.network.config.v1',
          assertionKind: 'configured',
        },
      ],
    },
  ],
  networkFacts: [],
  networkDiagnostics: [],
};

describe('cluster workspace projections', () => {
  it('uses the backend evidence-set membership for derived sources', () => {
    const summary: LinuxEvidenceSetSummary = {
      importSetId: 'set',
      name: 'Set',
      state: 'ready',
      memberCount: 2,
      readyCount: 2,
      failedCount: 0,
      capabilityLevel: 'complete',
      scopes: [],
      edges: [],
      derivedSources: [
        {
          dataSourceId: 'lv',
          kind: 'lvm_logical_volume',
          importState: 'ready',
          provenanceStatus: 'recorded',
          sourcePath: 'lv',
        },
      ],
      diagnostics: [],
      members: ['a', 'b'].map((id, index) => ({
        memberIndex: index,
        dataSourceId: id,
        sourceName: id,
        sourcePath: id,
        sourceKind: 'raw',
        importState: 'ready',
        hashStatus: 'unknown',
        provenanceStatus: 'recorded',
        addresses: [],
        roles: [],
        services: [],
        containers: [],
        diagnostics: [],
      })),
    };
    const ids = clusterSourceIds(
      [source('a'), source('b'), source('c'), source('lv', ['a', 'b']), source('external', ['a', 'c'])],
      summary,
    );
    expect([...ids]).toEqual(['a', 'b', 'lv']);
  });

  it('switches structure and network views using one scoped graph', () => {
    expect(clusterGraphView(graph, new Set(['a']), 'structure', '', '').nodes.map((item) => item.id)).toEqual(['host']);
    const network = clusterGraphView(graph, new Set(['a']), 'network', '', '');
    expect(network.nodes.map((item) => item.id)).toEqual(['host', 'interface']);
    expect(network.edges).toHaveLength(1);
    expect(clusterGraphView(graph, new Set(['a']), 'network', ' INTERFACE ', '').nodes.map((item) => item.id)).toEqual([
      'interface',
    ]);
    expect(clusterGraphView(graph, new Set(['a']), 'network', '', 'missing').nodes).toEqual([]);
  });

  it('keeps relationship evidence accessible for the same selected object in either view', () => {
    const selected = selectedClusterNode(graph, 'host');
    expect(selected.node?.id).toBe('host');
    expect(selected.evidence[0].fileId).toBe('network-file');
    expect(selected.evidence[0].lineNumber).toBe(3);
    expect(selectedClusterNode(graph, 'missing').evidence).toEqual([]);
  });
});
