import type { InfrastructureGraphNode } from '@/types/models';
import type { ClusterGraphView } from '../logic/cluster-workspace';

export interface NetworkPoint {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface NetworkCamera {
  panX: number;
  panY: number;
  zoom: number;
}

export interface NetworkBounds {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
  width: number;
  height: number;
}

export const NETWORK_HEADER_HEIGHT = 58;
export const NETWORK_ZOOM_BOUNDS = { min: 0.25, max: 2.5 } as const;

export const networkCanvasMetrics = {
  minimumWidth: 760,
  minimumHeight: 460,
  nodeHeight: 52,
  columnGap: 28,
  rowGap: 18,
} as const;

export function computeNetworkBounds(points: Map<string, NetworkPoint>): NetworkBounds | null {
  if (points.size === 0) return null;
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const point of points.values()) {
    minX = Math.min(minX, point.x - point.width / 2);
    maxX = Math.max(maxX, point.x + point.width / 2);
    minY = Math.min(minY, point.y - point.height / 2);
    maxY = Math.max(maxY, point.y + point.height / 2);
  }
  return { minX, minY, maxX, maxY, width: Math.max(1, maxX - minX), height: Math.max(1, maxY - minY) };
}

export function fitCameraToBounds(
  points: Map<string, NetworkPoint>,
  viewportWidth: number,
  viewportHeight: number,
): NetworkCamera {
  const bounds = computeNetworkBounds(points);
  if (!bounds) return { panX: 0, panY: 0, zoom: 1 };
  const padX = 24;
  const padTop = NETWORK_HEADER_HEIGHT + 20;
  const padBottom = 20;
  const availW = Math.max(1, viewportWidth - padX * 2);
  const availH = Math.max(1, viewportHeight - padTop - padBottom);
  const rawZoom = Math.min(availW / bounds.width, availH / bounds.height, 1.25);
  const zoom = Math.max(NETWORK_ZOOM_BOUNDS.min, Math.min(NETWORK_ZOOM_BOUNDS.max, rawZoom));
  const centerX = bounds.minX + bounds.width / 2;
  const centerY = bounds.minY + bounds.height / 2;
  const viewCenterX = viewportWidth / 2;
  const viewCenterY = padTop + availH / 2;
  return {
    zoom,
    panX: viewCenterX - centerX * zoom,
    panY: viewCenterY - centerY * zoom,
  };
}

export function screenToWorld(screenX: number, screenY: number, camera: NetworkCamera) {
  return {
    x: (screenX - camera.panX) / camera.zoom,
    y: (screenY - camera.panY) / camera.zoom,
  };
}

export function zoomCameraAtPoint(
  camera: NetworkCamera,
  screenX: number,
  screenY: number,
  nextZoom: number,
): NetworkCamera {
  const zoom = Math.max(NETWORK_ZOOM_BOUNDS.min, Math.min(NETWORK_ZOOM_BOUNDS.max, nextZoom));
  const world = screenToWorld(screenX, screenY, camera);
  return {
    zoom,
    panX: screenX - world.x * zoom,
    panY: screenY - world.y * zoom,
  };
}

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
