import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { SourceCaptureRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';
import { ReadOperationPlanSchema } from '@/gen/proto/meow/structure/operations/v1/operations_pb';
import { dependencies, storageOperations, storageRange } from '@/features/infrastructure/logic/storage-range';
import { authorizedRanges, changeSelection, selectedInputs } from '@/features/infrastructure/logic/storage-selection';
import { judgmentPeriod, periodInput, sameRelation } from '@/features/infrastructure/logic/judgments';
import {
  clusterSourceIds,
  clusterGraphView,
  selectedClusterNode,
  networkFactsForNode,
} from '@/features/infrastructure/logic/cluster-workspace';
import type { DataSourceSummary, InfrastructureGraph, InfrastructureGraphNode } from '@/types/models';
import { fileReference } from '../../support/evidence-reference';

describe('snapshot review', () => {
  it('binds the direction and role and keeps UTC boundaries to the second', () => {
    const edge = { sourceId: 'node', targetId: 'vm', role: 'hosts' };
    expect(sameRelation(edge, { ...edge })).toBe(true);
    expect(sameRelation(edge, { ...edge, sourceId: 'vm', targetId: 'node' })).toBe(false);
    expect(sameRelation(edge, { ...edge, role: 'manages' })).toBe(false);
    expect(judgmentPeriod(periodInput(0n), periodInput(59n))).toEqual({ validFrom: 0n, validUntil: 59n });
    expect(judgmentPeriod('', periodInput(0n))).toEqual({ validFrom: undefined, validUntil: 0n });
    expect(judgmentPeriod(periodInput(1n), periodInput(1n))).toBeUndefined();
    expect(judgmentPeriod('invalid', '')).toBeUndefined();
  });
});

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

describe('storage dependencies', () => {
  it('keeps authorization tied to the selected records and removes the disk with its last range', () => {
    const capture = create(SourceCaptureRefSchema, {
      source: { caseId: 'case', sourceId: 'disk', revision: 1n },
      acquisitionId: 'capture',
    });
    const key = 'disk-1';
    const rows = [{ key, capture }];
    const whole = changeSelection(new Map(), { type: 'select', key, checked: true });
    expect(selectedInputs(rows, whole).inputs).toEqual([{ capture, ranges: [] }]);
    const part = changeSelection(whole, { type: 'add', key, partition: { offset: 512n, length: 1024n } });
    const edited = changeSelection(part, { type: 'edit', key, index: 0, field: 'length', value: '512' });
    expect(selectedInputs(rows, edited).inputs).toEqual([{ capture, ranges: [{ start: 512n, length: 512n }] }]);
    expect(selectedInputs(rows, changeSelection(edited, { type: 'add', key })).inputs).toBeUndefined();
    const removed = changeSelection(edited, { type: 'remove', key, index: 0 });
    expect(selectedInputs(rows, removed)).toEqual({ selectedCount: 0, inputs: [] });
    expect(selectedInputs([{ key: 'disk-2', capture }], edited).inputs).toEqual([]);
  });

  it('keeps disjoint partition windows separate and refuses overlapping or blank selections', () => {
    const lower = { start: '0x200', length: '512' };
    const higher = { start: '1024', length: '4096' };
    expect(authorizedRanges([higher, lower])).toEqual([
      { start: 512n, length: 512n },
      { start: 1024n, length: 4096n },
    ]);
    expect(authorizedRanges([lower, { ...higher, start: '1023' }])).toBeUndefined();
    expect(authorizedRanges([{ start: '', length: '' }])).toBeUndefined();
  });

  it('follows only the captured parent revision when a disk is replaced', () => {
    const disk = source('disk');
    const lv = source('lv', ['disk', 'other']);
    const sources = [disk, lv, source('other')];
    disk.capture = create(SourceCaptureRefSchema, {
      source: { caseId: 'case', sourceId: disk.id, revision: 1n },
      acquisitionId: 'capture',
    });
    expect(dependencies(sources, disk).children.map((item) => item.id)).toEqual(['lv']);
    disk.capture.source!.revision = 2n;
    expect(dependencies(sources, disk).children).toEqual([]);
    expect(dependencies(sources, lv).parents.map((item) => item.revision)).toEqual([1n, 1n]);
  });

  it('preserves 64-bit ranges and rejects overflow and empty intervals', () => {
    expect(storageRange('0x20000000000001', '512')).toEqual({ start: 9007199254740993n, length: 512n });
    expect(storageRange('18446744073709551614', '1')?.length).toBe(1n);
    expect(storageRange('18446744073709551615', '1')).toBeUndefined();
    expect(storageRange('1', '0')).toBeUndefined();
    expect(storageRange('-1', '2')).toBeUndefined();
  });

  it('connects the target to its physical input without converting byte positions to numbers', () => {
    const range = { start: 9007199254740993n, length: 512n };
    const plan = create(ReadOperationPlanSchema, {
      rootOperationId: 'mapped',
      operations: [
        {
          id: 'disk',
          outputRange: range,
          operation: {
            case: 'readBackingRange',
            value: { backing: { capture: { source: { sourceId: 's1', revision: 3n } } }, range },
          },
        },
        {
          id: 'mapped',
          outputRange: { start: 0n, length: 512n },
          operation: {
            case: 'window',
            value: { input: { operationId: 'disk', range }, mapping: { objectVersion: 'version' } },
          },
        },
      ],
    });
    const [disk, view] = storageOperations(plan, new Map([['s1', 'Disk A']]));
    expect(disk.source).toEqual({ name: 'Disk A', revision: 3n });
    expect(disk.range?.start).toBe(range.start);
    expect(view).toMatchObject({ root: true, inputs: [1], version: 'version' });
  });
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
  it('limits the graph to batch members and their fully owned derived sources', () => {
    const ids = clusterSourceIds(
      [source('a'), source('b'), source('c'), source('lv', ['a', 'b']), source('external', ['a', 'c'])],
      ['a', 'b', 'lv'],
    );
    expect([...ids]).toEqual(['a', 'b', 'lv']);
    expect(clusterSourceIds([source('a')], []).size).toBe(0);
    expect([...clusterSourceIds([source('a')])]).toEqual(['a']);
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

  it('folds detail and noise nodes by default while keeping search and explicit missing filter intact', () => {
    const denseGraph: InfrastructureGraph = {
      nodes: [
        { ...node('cluster', 'environment', 'a'), kind: 'pve' },
        { ...node('host', 'environment', 'a'), kind: 'os_instance' },
        { ...node('part', 'storage', 'a'), kind: 'partition' },
        { ...node('fs', 'storage', 'a'), kind: 'filesystem' },
        { ...node('log', 'analysis', 'a'), kind: 'container_log' },
        { ...node('orphan-storage', 'storage', 'a'), kind: 'storage_object' },
        { ...node('lo', 'network', 'a'), kind: 'network_interface', name: 'lo' },
        { ...node('loopback-ip', 'network', 'a'), kind: 'ip_address', name: '127.0.0.1/8' },
        { ...node('missing-ip', 'network', 'a'), kind: 'ip_address', name: '192.0.2.99', status: 'missing' },
        { ...node('ens33', 'network', 'a'), kind: 'network_interface', name: 'ens33' },
        { ...node('ep', 'network', 'a'), kind: 'kubernetes_endpoint_slice' },
        { ...node('orphan-ip', 'network', 'a'), kind: 'ip_address', name: '10.0.0.9' },
      ],
      edges: [
        { sourceId: 'cluster', targetId: 'host', relationKind: 'contains', confidence: 'observed', evidence: [] },
        { sourceId: 'host', targetId: 'ens33', relationKind: 'contains', confidence: 'observed', evidence: [] },
        { sourceId: 'host', targetId: 'lo', relationKind: 'contains', confidence: 'observed', evidence: [] },
      ],
      networkFacts: [],
      networkDiagnostics: [],
    };
    const sources = new Set(['a']);

    const structureCompact = clusterGraphView(denseGraph, sources, 'structure', '', '', { showDetails: false });
    expect(structureCompact.nodes.map((item) => item.id)).toEqual(['cluster', 'host']);
    expect(structureCompact.hiddenDetailCount).toBe(4);
    expect(clusterGraphView(denseGraph, sources, 'structure', '', '', { showDetails: true }).nodes).toHaveLength(6);
    expect(
      clusterGraphView(denseGraph, sources, 'structure', 'part', '', { showDetails: false }).nodes.map(
        (item) => item.id,
      ),
    ).toEqual(['part']);

    const networkCompact = clusterGraphView(denseGraph, sources, 'network', '', '', { showDetails: false });
    expect(networkCompact.nodes.map((item) => item.id)).toEqual(['cluster', 'host', 'ens33']);
    expect(networkCompact.hiddenDetailCount).toBe(5);
    expect(
      clusterGraphView(denseGraph, sources, 'network', '', 'missing', { showDetails: false }).nodes.map(
        (item) => item.id,
      ),
    ).toEqual(['missing-ip']);
  });
});
