import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { TFunction } from 'i18next';
import { NetworkTopologyCanvas } from '@/features/infrastructure/containers/NetworkTopologyCanvasContainer';
import { NETWORK_HEADER_HEIGHT } from '@/features/infrastructure/visualization/network-layout';
import type { InfrastructureGraphNode } from '@/types/models';

const drawMock = vi.fn();

vi.mock('@/features/infrastructure/visualization/draw-network-topology', () => ({
  drawNetworkTopology: (...args: unknown[]) => drawMock(...args),
}));

const t = ((key: string) => key) as unknown as TFunction;

const nodes: InfrastructureGraphNode[] = [
  {
    id: 'host-a',
    domain: 'environment',
    kind: 'physical_host',
    name: 'Host A',
    status: 'observed',
    confidence: 'proven',
    sourceIds: ['a'],
    evidence: [],
  },
];

let resizeCallback: ResizeObserverCallback | undefined;
let containerWidth = 800;
let containerHeight = 500;

beforeEach(() => {
  drawMock.mockClear();
  resizeCallback = undefined;
  containerWidth = 800;
  containerHeight = 500;
  Object.defineProperty(HTMLElement.prototype, 'clientWidth', {
    configurable: true,
    get: () => containerWidth,
  });
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', {
    configurable: true,
    get: () => containerHeight,
  });
  HTMLCanvasElement.prototype.getContext = vi.fn(
    () => ({}) as CanvasRenderingContext2D,
  ) as unknown as typeof HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getBoundingClientRect = vi.fn(() => ({
    left: 0,
    top: 0,
    width: containerWidth,
    height: containerHeight,
    right: containerWidth,
    bottom: containerHeight,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  }));
  global.ResizeObserver = class {
    constructor(callback: ResizeObserverCallback) {
      resizeCallback = callback;
    }
    observe = vi.fn();
    unobserve = vi.fn();
    disconnect = vi.fn();
  } as unknown as typeof ResizeObserver;
});

afterEach(() => {
  vi.restoreAllMocks();
});

function latestDrawArgs() {
  const last = drawMock.mock.calls.at(-1);
  expect(last).toBeDefined();
  return {
    size: last![2] as { width: number; height: number },
    points: last![5] as Map<string, { x: number; y: number; width: number; height: number }>,
    camera: last![9] as { panX: number; panY: number; zoom: number },
  };
}

function dispatchPointer(
  target: Element,
  type: 'pointerdown' | 'pointermove' | 'pointerup',
  props: { button?: number; pointerId: number; clientX: number; clientY: number },
) {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperties(event, {
    button: { value: props.button ?? 0 },
    pointerId: { value: props.pointerId },
    clientX: { value: props.clientX },
    clientY: { value: props.clientY },
  });
  fireEvent(target, event);
}

describe('NetworkTopologyCanvas', () => {
  it('adapts canvas dimensions to the real container size via ResizeObserver', () => {
    render(<NetworkTopologyCanvas nodes={nodes} edges={[]} onSelect={vi.fn()} t={t} view="structure" />);
    const canvas = screen.getByRole('img', { name: 'infrastructure.networkTopology.canvasLabel' });
    expect(latestDrawArgs().size).toEqual({ width: 800, height: 500 });
    expect(canvas.style.width).toBe('800px');
    expect(canvas.style.height).toBe('500px');

    act(() => {
      containerWidth = 1040;
      containerHeight = 620;
      resizeCallback?.([], {} as ResizeObserver);
    });
    expect(latestDrawArgs().size).toEqual({ width: 1040, height: 620 });
    expect(canvas.style.width).toBe('1040px');
    expect(canvas.style.height).toBe('620px');
  });

  it('pans on pointer drag without selecting, ignores header clicks, and hit-tests inverse camera coordinates', () => {
    const onSelect = vi.fn();
    render(<NetworkTopologyCanvas nodes={nodes} edges={[]} onSelect={onSelect} t={t} view="structure" />);
    const canvas = screen.getByRole('img', { name: 'infrastructure.networkTopology.canvasLabel' });
    const initial = latestDrawArgs().camera;

    dispatchPointer(canvas, 'pointerdown', { button: 0, pointerId: 1, clientX: 200, clientY: 200 });
    dispatchPointer(canvas, 'pointermove', { pointerId: 1, clientX: 260, clientY: 230 });
    dispatchPointer(canvas, 'pointerup', { pointerId: 1, clientX: 260, clientY: 230 });

    const panned = latestDrawArgs().camera;
    expect(panned.panX).toBeCloseTo(initial.panX + 60, 4);
    expect(panned.panY).toBeCloseTo(initial.panY + 30, 4);
    expect(onSelect).not.toHaveBeenCalled();

    dispatchPointer(canvas, 'pointerdown', {
      button: 0,
      pointerId: 2,
      clientX: 480,
      clientY: NETWORK_HEADER_HEIGHT - 10,
    });
    dispatchPointer(canvas, 'pointerup', { pointerId: 2, clientX: 480, clientY: NETWORK_HEADER_HEIGHT - 10 });
    expect(onSelect).not.toHaveBeenCalled();

    const { points, camera } = latestDrawArgs();
    const point = points.get('host-a')!;
    const screenX = point.x * camera.zoom + camera.panX;
    const screenY = point.y * camera.zoom + camera.panY;
    dispatchPointer(canvas, 'pointerdown', { button: 0, pointerId: 3, clientX: screenX, clientY: screenY });
    dispatchPointer(canvas, 'pointerup', { pointerId: 3, clientX: screenX, clientY: screenY });
    expect(onSelect).toHaveBeenCalledWith('host-a');
  });

  it('zooms around the cursor on wheel events and reports the new zoom level', () => {
    const onZoomChange = vi.fn();
    render(
      <NetworkTopologyCanvas
        nodes={nodes}
        edges={[]}
        onSelect={vi.fn()}
        onZoomChange={onZoomChange}
        t={t}
        view="structure"
      />,
    );
    const canvas = screen.getByRole('img', { name: 'infrastructure.networkTopology.canvasLabel' });
    const before = latestDrawArgs().camera;
    const anchorX = 400;
    const anchorY = 260;
    const worldBeforeX = (anchorX - before.panX) / before.zoom;
    const worldBeforeY = (anchorY - before.panY) / before.zoom;

    fireEvent.wheel(canvas, { clientX: anchorX, clientY: anchorY, deltaY: -120 });

    const after = latestDrawArgs().camera;
    expect(after.zoom).toBeGreaterThan(before.zoom);
    expect((anchorX - after.panX) / after.zoom).toBeCloseTo(worldBeforeX, 4);
    expect((anchorY - after.panY) / after.zoom).toBeCloseTo(worldBeforeY, 4);
    expect(onZoomChange).toHaveBeenLastCalledWith(after.zoom);
  });
});
