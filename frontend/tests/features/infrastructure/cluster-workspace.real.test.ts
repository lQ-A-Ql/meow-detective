import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { clusterGraphView, selectedClusterNode } from '@/features/infrastructure/logic/cluster-workspace';
import type { InfrastructureGraph } from '@/types/models';

const output = process.env.FORENSICS_CLUSTER_GRAPH_OUTPUT;

describe.skipIf(!output)('native LVM infrastructure response', () => {
  it('preserves native PV/VG identities, links, and evidence through the rendered graph model', () => {
    const graph: InfrastructureGraph = JSON.parse(readFileSync(output!, 'utf8'));
    const sourceIds = new Set(graph.nodes.flatMap((node) => node.sourceIds));
    const structure = clusterGraphView(graph, sourceIds, 'structure', '', '');
    const group = structure.nodes.filter((node) => node.kind === 'volume_group');
    const physical = structure.nodes.filter((node) => node.kind === 'lvm_physical_volume');
    const volumes = structure.nodes.filter((node) => node.kind === 'logical_volume');
    expect(group).toHaveLength(1);
    expect(physical).toHaveLength(2);
    expect(volumes).toHaveLength(1);
    expect(
      structure.edges.some((edge) => edge.sourceId === volumes[0].id && edge.relationKind === 'materializes_as'),
    ).toBe(true);
    expect(structure.nodes.filter((node) => node.kind === 'filesystem').map((node) => node.name)).toEqual(['Ext4']);
    expect(
      structure.edges.filter((edge) => edge.targetId === group[0].id && edge.relationKind === 'member_of'),
    ).toHaveLength(2);
    const inspected = selectedClusterNode(graph, group[0].id);
    expect(inspected.evidence.some((item) => item.parser === 'fs-lvm')).toBe(true);
    expect(new Set(structure.nodes.map((node) => node.id)).size).toBe(structure.nodes.length);
  });
});
