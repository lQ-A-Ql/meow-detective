import { useEffect, useMemo, useRef, useState, type MouseEvent, type KeyboardEvent } from 'react';
import type { TFunction } from 'i18next';
import type { InfrastructureGraphEdge, InfrastructureGraphNode } from '@/types/models';
import { drawNetworkTopology } from './visualization/draw-network-topology';
import { hitNetworkNode, layoutNetworkNodes, networkCanvasHeight } from './visualization/network-layout';
import type { ClusterGraphView } from './logic/cluster-workspace';

export function useNetworkTopologyCanvasModel({
  nodes,
  edges,
  selectedId,
  onSelect,
  t,
  view = 'network',
  zoom = 1,
}: {
  nodes: InfrastructureGraphNode[];
  edges: InfrastructureGraphEdge[];
  selectedId?: string;
  onSelect: (id: string) => void;
  t: TFunction;
  view?: ClusterGraphView;
  zoom?: number;
}) {
  const containerRef = useRef<HTMLDivElement>(null);

  const canvasRef = useRef<HTMLCanvasElement>(null);

  const [size, setSize] = useState({ width: 1280, height: 640 });
  const [panY, setPanY] = useState(0);

  const points = useMemo(
    () => layoutNetworkNodes(nodes, size.width, size.height, view),
    [nodes, size.height, size.width, view],
  );
  const viewportPoints = useMemo(
    () => new Map([...points].map(([id, point]) => [id, { ...point, y: point.y - panY }])),
    [points, panY],
  );
  const contentHeight = networkCanvasHeight(nodes, view);

  useEffect(() => {
    const element = containerRef.current;
    if (!element) return;
    const update = () => setSize({ width: Math.max(1280, element.clientWidth), height: 640 });
    update();
    const observer = new ResizeObserver(update);
    observer.observe(element);
    return () => observer.disconnect();
  }, [nodes, view]);

  useEffect(() => {
    const canvas = canvasRef.current;
    const context = canvas?.getContext('2d');
    if (!canvas || !context) return;
    const ratio = window.devicePixelRatio || 1;
    canvas.width = size.width * ratio;
    canvas.height = size.height * ratio;
    context.scale(ratio, ratio);
    canvas.style.width = `${size.width * zoom}px`;
    canvas.style.height = `${size.height * zoom}px`;
    drawNetworkTopology(context, canvas, size, nodes, edges, viewportPoints, selectedId, t, view);
  }, [edges, nodes, viewportPoints, selectedId, size, t, view, zoom]);

  useEffect(() => {
    const point = selectedId ? points.get(selectedId) : undefined;
    setPanY((previous) =>
      point && (point.y < previous + 70 || point.y > previous + size.height - 35)
        ? Math.max(0, Math.min(contentHeight - size.height, point.y - size.height / 2))
        : Math.min(previous, Math.max(0, contentHeight - size.height)),
    );
  }, [selectedId, points, size.height, contentHeight]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const scroll = (event: WheelEvent) => {
      if (contentHeight <= size.height) return;
      event.preventDefault();
      setPanY((previous) => Math.max(0, Math.min(contentHeight - size.height, previous + event.deltaY / zoom)));
    };
    canvas.addEventListener('wheel', scroll, { passive: false });
    return () => canvas.removeEventListener('wheel', scroll);
  }, [contentHeight, size.height, zoom]);

  const handleClick = (event: MouseEvent<HTMLCanvasElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    onSelect(
      hitNetworkNode(
        viewportPoints,
        ((event.clientX - rect.left) / rect.width) * size.width,
        ((event.clientY - rect.top) / rect.height) * size.height,
      ) ?? '',
    );
  };
  const handleKeyDown = (event: KeyboardEvent<HTMLCanvasElement>) => {
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key) || !nodes.length)
      return;
    event.preventDefault();
    const previous = nodes.findIndex((node) => node.id === selectedId);
    const index =
      event.key === 'Home'
        ? 0
        : event.key === 'End'
          ? nodes.length - 1
          : previous < 0
            ? ['ArrowLeft', 'ArrowUp'].includes(event.key)
              ? nodes.length - 1
              : 0
            : (previous + (['ArrowLeft', 'ArrowUp'].includes(event.key) ? -1 : 1) + nodes.length) % nodes.length;
    onSelect(nodes[index].id);
  };
  return { t, containerRef, canvasRef, handleClick, handleKeyDown };
}
