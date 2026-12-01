import type { TFunction } from 'i18next';
import type { InfrastructureGraphEdge, InfrastructureGraphNode } from '@/types/models';
import { resolveInfrastructureVisualizationPalette } from '@/design/visualization-tokens';
import { kindLabel, stateLabel } from '../logic/labels';
import type { NetworkPoint } from './network-layout';
import type { ClusterGraphView } from '../logic/cluster-workspace';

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
) {
  const palette = resolveInfrastructureVisualizationPalette(element);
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
  context.rect(0, 58, size.width, size.height - 58);
  context.clip();

  for (const edge of edges) {
    const source = points.get(edge.sourceId);
    const target = points.get(edge.targetId);
    if (!source || !target) continue;
    context.strokeStyle = palette.edge;
    const networkLink = ['candidate', 'missing', 'conflict', 'conflicted'].includes(edge.confidence);
    context.lineWidth = networkLink ? 2 : 1.6;
    context.setLineDash(networkLink ? [3, 3] : []);
    const direction = target.x >= source.x ? 1 : -1;
    const startX = source.x + (direction * source.width) / 2;
    const endX = target.x - (direction * target.width) / 2;
    const bend = source.x === target.x ? source.x + source.width : (source.x + target.x) / 2;
    context.beginPath();
    context.moveTo(startX, source.y);
    context.bezierCurveTo(bend, source.y, bend, target.y, endX, target.y);
    context.stroke();
    context.setLineDash([]);
    const angle = Math.atan2(0, endX - bend);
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
    if (!point || point.y + point.height < 58 || point.y - point.height > size.height) continue;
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
