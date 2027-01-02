import type { TFunction } from 'i18next';
import type { InfrastructureGraphEdge, InfrastructureGraphNode } from '@/types/models';
import { resolveInfrastructureVisualizationPalette } from '@/design/visualization-tokens';
import { kindLabel, stateLabel } from '../logic/labels';
import { NETWORK_HEADER_HEIGHT, type NetworkCamera, type NetworkPoint } from './network-layout';
import type { ClusterGraphView } from '../logic/cluster-workspace';

const CULL_MARGIN = 64;

export function drawNetworkTopology(
  context: CanvasRenderingContext2D,
  element: Element,
  size: { width: number; height: number },
  nodes: InfrastructureGraphNode[],
  edges: InfrastructureGraphEdge[],
  points: Map<string, NetworkPoint>,
  selectedId: string | undefined,
  t: TFunction,
  view: ClusterGraphView = 'network',
  camera: NetworkCamera = { panX: 0, panY: 0, zoom: 1 },
  dpr = 1,
) {
  const palette = resolveInfrastructureVisualizationPalette(element);
  context.setTransform(dpr, 0, 0, dpr, 0, 0);
  context.clearRect(0, 0, size.width, size.height);
  context.fillStyle = palette.canvas;
  context.fillRect(0, 0, size.width, size.height);
  context.fillStyle = palette.text;
  context.font = `13px ${palette.fontFamily}`;
  context.fillText(t(`clusterWorkspace.views.${view}`), 18, 28);
  context.fillStyle = palette.muted;
  context.font = `10px ${palette.fontFamily}`;
  context.fillText(t('infrastructure.networkTopology.hint'), 18, 46);
  context.save();
  context.beginPath();
  context.rect(0, NETWORK_HEADER_HEIGHT, size.width, Math.max(0, size.height - NETWORK_HEADER_HEIGHT));
  context.clip();
  context.setTransform(dpr * camera.zoom, 0, 0, dpr * camera.zoom, dpr * camera.panX, dpr * camera.panY);

  const minWorldX = (0 - camera.panX) / camera.zoom - CULL_MARGIN;
  const maxWorldX = (size.width - camera.panX) / camera.zoom + CULL_MARGIN;
  const minWorldY = (NETWORK_HEADER_HEIGHT - camera.panY) / camera.zoom - CULL_MARGIN;
  const maxWorldY = (size.height - camera.panY) / camera.zoom + CULL_MARGIN;

  for (const edge of edges) {
    const source = points.get(edge.sourceId);
    const target = points.get(edge.targetId);
    if (!source || !target) continue;
    const sameColumn = source.x === target.x;
    const edgeMinX = Math.min(source.x - source.width / 2, target.x - target.width / 2);
    const edgeMaxX = Math.max(source.x + source.width / 2, target.x + target.width / 2) + (sameColumn ? 48 : 0);
    const edgeMinY = Math.min(source.y - source.height / 2, target.y - target.height / 2);
    const edgeMaxY = Math.max(source.y + source.height / 2, target.y + target.height / 2);
    if (edgeMaxX < minWorldX || edgeMinX > maxWorldX || edgeMaxY < minWorldY || edgeMinY > maxWorldY) continue;

    context.strokeStyle = palette.edge;
    const networkLink = ['candidate', 'missing', 'conflict', 'conflicted'].includes(edge.confidence);
    context.lineWidth = networkLink ? 2 : 1.6;
    context.setLineDash(networkLink ? [3, 3] : []);
    const direction = target.x >= source.x ? 1 : -1;
    const startX = sameColumn ? source.x + source.width / 2 : source.x + (direction * source.width) / 2;
    const endX = sameColumn ? target.x + target.width / 2 : target.x - (direction * target.width) / 2;
    const bend = sameColumn ? startX + 36 : (source.x + target.x) / 2;
    context.beginPath();
    context.moveTo(startX, source.y);
    context.bezierCurveTo(bend, source.y, bend, target.y, endX, target.y);
    context.stroke();
    context.setLineDash([]);
    const angle = sameColumn ? Math.PI : Math.atan2(0, endX - bend);
    context.fillStyle = palette.edge;
    context.beginPath();
    context.moveTo(endX, target.y);
    context.lineTo(endX - 6 * Math.cos(angle - Math.PI / 6), target.y - 6 * Math.sin(angle - Math.PI / 6));
    context.lineTo(endX - 6 * Math.cos(angle + Math.PI / 6), target.y - 6 * Math.sin(angle + Math.PI / 6));
    context.closePath();
    context.fill();
  }

  for (const node of nodes) {
    const point = points.get(node.id);
    if (
      !point ||
      point.x + point.width / 2 < minWorldX ||
      point.x - point.width / 2 > maxWorldX ||
      point.y + point.height / 2 < minWorldY ||
      point.y - point.height / 2 > maxWorldY
    ) {
      continue;
    }
    const selected = selectedId === node.id;
    context.fillStyle = palette[node.domain];
    context.strokeStyle = selected ? palette.selected : palette.border;
    context.lineWidth = selected ? 3 : 1;
    context.setLineDash(['missing', 'candidate', 'needs_evidence'].includes(node.status) ? [4, 3] : []);
    context.beginPath();
    context.roundRect(point.x - point.width / 2, point.y - point.height / 2, point.width, point.height, 5);
    context.fill();
    context.stroke();
    context.setLineDash([]);
    context.fillStyle = palette.text;
    context.font = `${selected ? '600 ' : ''}11px ${palette.fontFamily}`;
    context.fillText(trim(node.name, point.width - 26), point.x - point.width / 2 + 14, point.y - 3);
    context.fillStyle = palette.muted;
    context.font = `9px ${palette.fontFamily}`;
    context.fillText(
      trim(`${kindLabel(node.kind, t)} · ${stateLabel(node.status, t)}`, point.width - 26),
      point.x - point.width / 2 + 14,
      point.y + 14,
    );
  }
  context.restore();
}

function trim(value: string, width: number) {
  if (value.length * 6 <= width) return value;
  return `${value.slice(0, Math.max(1, Math.floor(width / 6) - 1))}…`;
}
