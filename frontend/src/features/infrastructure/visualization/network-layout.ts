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
  const occupiedColumns = columns.filter((column) => column.length > 0);
  const points = new Map<string, NetworkPoint>();
  if (occupiedColumns.length === 0) return points;
  const paddingX = 24;
  const usableWidth = Math.max(180, width - paddingX * 2);
  const laneWidth = usableWidth / occupiedColumns.length;
  const nodeWidth = Math.min(260, Math.max(180, laneWidth - networkCanvasMetrics.columnGap));
  const minX = nodeWidth / 2 + 12;
  const maxX = Math.max(minX, width - nodeWidth / 2 - 12);
  occupiedColumns.forEach((column, occupiedIndex) => {
    const rawX = paddingX + occupiedIndex * laneWidth + laneWidth / 2;
    const x = Math.min(maxX, Math.max(minX, rawX));
    column.forEach((node, index) => {
      points.set(node.id, {
        x,
        y: 72 + index * (networkCanvasMetrics.nodeHeight + networkCanvasMetrics.rowGap),
        width: nodeWidth,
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
