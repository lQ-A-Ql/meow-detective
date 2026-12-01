import type { InfrastructureGraphNode } from '@/types/models';
import type { ClusterGraphView } from '../logic/cluster-workspace';

export interface NetworkPoint {
  x: number;
  y: number;
  width: number;
  height: number;
}

export const networkCanvasMetrics = {
  minimumWidth: 760,
  minimumHeight: 460,
  nodeHeight: 52,
  columnGap: 28,
  rowGap: 18,
} as const;

export function networkCanvasHeight(nodes: InfrastructureGraphNode[], view: ClusterGraphView = 'network') {
  const rows = Math.max(
    1,
    ...Array.from({ length: 5 }, (_, lane) => nodes.filter((node) => nodeLane(node, view) === lane).length),
  );
  return Math.max(
    networkCanvasMetrics.minimumHeight,
    rows * (networkCanvasMetrics.nodeHeight + networkCanvasMetrics.rowGap) + 96,
  );
}

export function layoutNetworkNodes(
  nodes: InfrastructureGraphNode[],
  width: number,
  _height: number,
  view: ClusterGraphView = 'network',
) {
  const columns = Array.from({ length: 5 }, (_, lane) => nodes.filter((node) => nodeLane(node, view) === lane));
  const points = new Map<string, NetworkPoint>();
  const laneWidth = width / 5;
  columns.forEach((column, lane) => {
    column.forEach((node, index) => {
      points.set(node.id, {
        x: lane * laneWidth + laneWidth / 2,
        y: 72 + index * (networkCanvasMetrics.nodeHeight + networkCanvasMetrics.rowGap),
        width: Math.max(180, laneWidth - networkCanvasMetrics.columnGap * 2),
        height: networkCanvasMetrics.nodeHeight,
      });
    });
  });
  return points;
}

function nodeLane(node: InfrastructureGraphNode, view: ClusterGraphView) {
  if (['pve', 'ceph', 'ceph_cluster', 'kubernetes', 'cluster'].includes(node.kind)) return 0;
  if (['physical_host', 'os_instance', 'virtual_machine'].includes(node.kind)) return 1;
  if (view === 'network') {
    if (['network_interface', 'cni_network', 'kubernetes_node'].includes(node.kind)) return 2;
    if (['ip_address', 'network_subnet', 'kubernetes_service', 'kubernetes_ingress'].includes(node.kind)) return 3;
    return 4;
  }
  if (['e01', 'raw', 'md_raid', 'lvm_physical_volume', 'partition', 'ceph_osd', 'osd'].includes(node.kind)) return 2;
  if (node.domain === 'storage' || ['volume_group', 'logical_volume', 'filesystem'].includes(node.kind)) return 3;
  return 4;
}

export function hitNetworkNode(points: Map<string, NetworkPoint>, x: number, y: number) {
  return [...points.entries()].find(
    ([, point]) =>
      x >= point.x - point.width / 2 &&
      x <= point.x + point.width / 2 &&
      y >= point.y - point.height / 2 &&
      y <= point.y + point.height / 2,
  )?.[0];
}
