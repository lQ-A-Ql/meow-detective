import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import type { TFunction } from 'i18next';
import type { InfrastructureGraphEdge, InfrastructureGraphNode } from '@/types/models';
import { drawNetworkTopology } from './visualization/draw-network-topology';
import {
  fitCameraToBounds,
  hitNetworkNode,
  layoutNetworkNodes,
  NETWORK_HEADER_HEIGHT,
  screenToWorld,
  zoomCameraAtPoint,
  type NetworkCamera,
} from './visualization/network-layout';
import type { ClusterGraphView } from './logic/cluster-workspace';

const DRAG_THRESHOLD_PX = 4;

interface DragState {
  pointerId: number;
  startClientX: number;
  startClientY: number;
  startPanX: number;
  startPanY: number;
  moved: boolean;
}

export function useNetworkTopologyCanvasModel({
  nodes,
  edges,
  selectedId,
  onSelect,
  t,
  view = 'network',
  zoom = 1,
  onZoomChange,
  fitVersion = 0,
}: {
  nodes: InfrastructureGraphNode[];
  edges: InfrastructureGraphEdge[];
  selectedId?: string;
  onSelect: (id: string) => void;
  t: TFunction;
  view?: ClusterGraphView;
  zoom?: number;
  onZoomChange?: (zoom: number) => void;
  fitVersion?: number;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const dragRef = useRef<DragState | null>(null);
  const [size, setSize] = useState({ width: 960, height: 520 });
  const [hasMeasured, setHasMeasured] = useState(false);
  const [camera, setCamera] = useState<NetworkCamera>({ panX: 0, panY: 0, zoom: 1 });
  const [dragging, setDragging] = useState(false);
  const cameraRef = useRef(camera);
  cameraRef.current = camera;

  const worldWidth = Math.max(size.width, 960);
  const points = useMemo(
    () => layoutNetworkNodes(nodes, worldWidth, size.height, view),
    [nodes, size.height, worldWidth, view],
  );
  const nodeSignature = useMemo(() => `${view}:${nodes.map((node) => node.id).join(',')}`, [nodes, view]);

  useEffect(() => {
    const element = containerRef.current;
    if (!element) return;
    const update = () => {
      const nextWidth = Math.max(320, Math.floor(element.clientWidth));
      const nextHeight = Math.max(240, Math.floor(element.clientHeight));
      setSize((prev) =>
        prev.width === nextWidth && prev.height === nextHeight ? prev : { width: nextWidth, height: nextHeight },
      );
      setHasMeasured(true);
    };
    update();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(update);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!hasMeasured || points.size === 0) return;
    const fitted = fitCameraToBounds(points, size.width, size.height);
    setCamera(fitted);
    onZoomChange?.(fitted.zoom);
    // Refit only on view/node-set changes, initial measurement, or explicit fit requests.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nodeSignature, fitVersion, hasMeasured]);

  useEffect(() => {
    setCamera((previous) => {
      if (Math.abs(zoom - previous.zoom) <= 0.001) return previous;
      return zoomCameraAtPoint(previous, size.width / 2, (NETWORK_HEADER_HEIGHT + size.height) / 2, zoom);
    });
  }, [zoom, size.width, size.height]);

  useEffect(() => {
    const canvas = canvasRef.current;
    const context = canvas?.getContext('2d');
    if (!canvas || !context) return;
    const dpr = window.devicePixelRatio || 1;
    canvas.width = Math.max(1, Math.floor(size.width * dpr));
    canvas.height = Math.max(1, Math.floor(size.height * dpr));
    canvas.style.width = `${size.width}px`;
    canvas.style.height = `${size.height}px`;
    drawNetworkTopology(context, canvas, size, nodes, edges, points, selectedId, t, view, camera, dpr);
  }, [camera, edges, nodes, points, selectedId, size, t, view]);

  useEffect(() => {
    if (!selectedId) return;
    const point = points.get(selectedId);
    if (!point) return;
    setCamera((previous) => {
      const sx = point.x * previous.zoom + previous.panX;
      const sy = point.y * previous.zoom + previous.panY;
      const inside = sx >= 40 && sx <= size.width - 40 && sy >= NETWORK_HEADER_HEIGHT + 30 && sy <= size.height - 30;
      if (inside) return previous;
      return {
        ...previous,
        panX: size.width / 2 - point.x * previous.zoom,
        panY: (NETWORK_HEADER_HEIGHT + size.height) / 2 - point.y * previous.zoom,
      };
    });
  }, [selectedId, points, size.width, size.height]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const handleWheel = (event: WheelEvent) => {
      event.preventDefault();
      const rect = canvas.getBoundingClientRect();
      const mx = event.clientX - rect.left;
      const my = event.clientY - rect.top;
      const factor = event.deltaY < 0 ? 1.12 : 1 / 1.12;
      const next = zoomCameraAtPoint(cameraRef.current, mx, my, cameraRef.current.zoom * factor);
      setCamera(next);
      onZoomChange?.(next.zoom);
    };
    canvas.addEventListener('wheel', handleWheel, { passive: false });
    return () => canvas.removeEventListener('wheel', handleWheel);
  }, [onZoomChange]);

  const handlePointerDown = (event: PointerEvent<HTMLCanvasElement>) => {
    if (event.button !== 0) return;
    dragRef.current = {
      pointerId: event.pointerId,
      startClientX: event.clientX,
      startClientY: event.clientY,
      startPanX: cameraRef.current.panX,
      startPanY: cameraRef.current.panY,
      moved: false,
    };
    if (typeof event.currentTarget.setPointerCapture === 'function') {
      event.currentTarget.setPointerCapture(event.pointerId);
    }
  };

  const handlePointerMove = (event: PointerEvent<HTMLCanvasElement>) => {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId) return;
    const dx = event.clientX - drag.startClientX;
    const dy = event.clientY - drag.startClientY;
    if (!drag.moved && Math.hypot(dx, dy) > DRAG_THRESHOLD_PX) {
      drag.moved = true;
      setDragging(true);
    }
    if (drag.moved) {
      setCamera((previous) => ({ ...previous, panX: drag.startPanX + dx, panY: drag.startPanY + dy }));
    }
  };

  const finishPointer = (event: PointerEvent<HTMLCanvasElement>, selectOnClick: boolean) => {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId) return;
    dragRef.current = null;
    setDragging(false);
    if (typeof event.currentTarget.releasePointerCapture === 'function') {
      try {
        event.currentTarget.releasePointerCapture(event.pointerId);
      } catch {
        // Ignore if capture was already released by the browser.
      }
    }
    if (selectOnClick && !drag.moved) {
      const rect = event.currentTarget.getBoundingClientRect();
      const screenX = event.clientX - rect.left;
      const screenY = event.clientY - rect.top;
      if (screenY < NETWORK_HEADER_HEIGHT) return;
      const world = screenToWorld(screenX, screenY, cameraRef.current);
      onSelect(hitNetworkNode(points, world.x, world.y) ?? '');
    }
  };

  const handlePointerUp = (event: PointerEvent<HTMLCanvasElement>) => finishPointer(event, true);
  const handlePointerCancel = (event: PointerEvent<HTMLCanvasElement>) => finishPointer(event, false);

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

  return {
    t,
    containerRef,
    canvasRef,
    size,
    camera,
    dragging,
    handlePointerDown,
    handlePointerMove,
    handlePointerUp,
    handlePointerCancel,
    handleKeyDown,
  };
}
