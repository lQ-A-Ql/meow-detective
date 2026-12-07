import { describe, expect, it } from 'vitest';
import {
  clusterSourceIds,
  clusterGraphView,
  selectedClusterNode,
  networkFactsForNode,
} from '@/features/infrastructure/logic/cluster-workspace';
import type {
  DataSourceSummary,
  InfrastructureGraph,
  InfrastructureGraphNode,
  LinuxEvidenceSetSummary,
} from '@/types/models';
import { fileReference } from '../../support/evidence-reference';

const source = (id: string, parents: string[] = []): DataSourceSummary => ({
  id,
  name: id,
  kind: parents.length ? 'lvm_logical_volume' : 'raw',
  platform: 'linux',
  sourcePath: id,
  importedAt: '2026-12-01T00:00:00Z',
  warnings: [],
  partitions: [],
  linuxRootMounts: [],
  derivation: parents.length
    ? {
        relationKind: 'lvm_logical_volume',
        parents: parents.map((id) => ({ dataSourceId: id, name: id, kind: 'raw', revision: 1n })),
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
});

const graph: InfrastructureGraph = {
  nodes: [node('host', 'environment', 'a'), node('interface', 'network', 'a'), node('foreign', 'network', 'b')],
  edges: [
    {
      sourceId: 'host',
      targetId: 'interface',
      relationKind: 'contains',
      confidence: 'observed',
      evidence: [
        {
          dataSourceId: 'a',
          evidenceRef: fileReference('a', 'network-file'),
          sourcePath: '/etc/network/interfaces',
          lineNumber: 3n,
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
      mdraidArrays: [],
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
    expect(selected.evidence[0].evidenceRef).toEqual(fileReference('a', 'network-file'));
    expect(selected.evidence[0].lineNumber).toBe(3n);
    expect(selectedClusterNode(graph, 'missing').evidence).toEqual([]);
  });

  it('compares case, source, revision, catalog and local ID for merged CNI evidence', () => {
    const evidence = graph.edges[0].evidence[0];
    const selected = {
      ...node('cni', 'network', 'a'),
      kind: 'cni_network',
      sourceIds: ['a', 'b'],
      evidence: [evidence],
    };
    const base = {
      id: 'fact',
      dataSourceId: 'a',
      environmentObjectId: 'host',
      fileId: 'network-file',
      evidenceRef: fileReference('a', 'network-file'),
      sourcePath: '/etc/cni/net.d/network.conflist',
      lineNumber: 1n,
      factKind: 'cni_network',
      subject: 'plugin',
      value: 'bridge',
      assertionKind: 'configured',
      confidence: 'candidate',
      parser: 'cni',
    };
    expect(networkFactsForNode(selected, [base])).toEqual([base]);
    for (const reference of [
      fileReference('b', 'network-file'),
      fileReference('a', 'network-file', 'another-case'),
      fileReference('a', 'network-file', 'case', 2n),
      fileReference('a', 'network-file', 'case', 1n, 'another-catalog'),
      fileReference('a', 'another-file'),
    ]) {
      expect(networkFactsForNode(selected, [{ ...base, evidenceRef: reference }])).toEqual([]);
      const different = {
        ...graph,
        nodes: [{ ...graph.nodes[0], evidence: [evidence] }],
        edges: [{ ...graph.edges[0], evidence: [{ ...evidence, evidenceRef: reference }] }],
      };
      expect(selectedClusterNode(different, 'host').evidence).toHaveLength(2);
    }
  });
});
