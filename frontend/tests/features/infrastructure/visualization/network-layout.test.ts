import { describe, expect, it } from 'vitest';
import {
  computeNetworkBounds,
  fitCameraToBounds,
  hitNetworkNode,
  layoutNetworkNodes,
  NETWORK_HEADER_HEIGHT,
  NETWORK_ZOOM_BOUNDS,
  networkCanvasHeight,
  networkCanvasMetrics,
  screenToWorld,
  zoomCameraAtPoint,
  type NetworkPoint,
} from '@/features/infrastructure/visualization/network-layout';
import type { InfrastructureGraphNode } from '@/types/models';

const node = (id: string, kind: string): InfrastructureGraphNode => ({
  id,
  domain: 'environment',
  kind,
  name: id,
  status: 'ready',
  confidence: 'candidate',
  sourceIds: [],
  evidence: [],
});

describe('networkCanvasHeight', () => {
  it('never drops below the minimum canvas height for zero or a single row of nodes', () => {
    expect(networkCanvasHeight([])).toBe(networkCanvasMetrics.minimumHeight);
    expect(networkCanvasHeight([node('a', 'physical_host'), node('b', 'pve'), node('c', 'virtual_machine')])).toBe(
      networkCanvasMetrics.minimumHeight,
    );
  });

  it('grows with the largest lane so nodes never overlap', () => {
    const nodes = Array.from({ length: 30 }, (_, index) => node(`n-${index}`, 'physical_host'));

    expect(networkCanvasHeight(nodes)).toBe(30 * (networkCanvasMetrics.nodeHeight + networkCanvasMetrics.rowGap) + 96);
  });
});

describe('layoutNetworkNodes', () => {
  it('returns an empty map for an empty graph', () => {
    expect(layoutNetworkNodes([], 900, 600).size).toBe(0);
  });

  it('places cluster boundaries before member operating systems', () => {
    const points = layoutNetworkNodes(
      [
        node('host-a', 'physical_host'),
        node('host-b', 'physical_host'),
        node('pve', 'pve'),
        node('ceph', 'ceph_cluster'),
        node('k8s', 'kubernetes'),
        node('vm-1', 'virtual_machine'),
        node('os-1', 'os_instance'),
      ],
      900,
      600,
    );

    const hostA = points.get('host-a')!;
    const pve = points.get('pve')!;
    const ceph = points.get('ceph')!;
    const k8s = points.get('k8s')!;
    const vm1 = points.get('vm-1')!;
    const os1 = points.get('os-1')!;

    expect(pve.x).toBe(ceph.x);
    expect(pve.x).toBe(k8s.x);
    expect(hostA.x).toBe(vm1.x);
    expect(hostA.x).toBe(os1.x);
    expect(pve.x).toBeLessThan(hostA.x);
    expect(pve.x - pve.width / 2).toBeGreaterThanOrEqual(0);
    expect(hostA.x + hostA.width / 2).toBeLessThanOrEqual(900);
    expect(hostA.y).toBe(72);
    expect(points.get('host-b')?.y).toBe(72 + networkCanvasMetrics.nodeHeight + networkCanvasMetrics.rowGap);
    expect(os1.y).toBe(72 + 3 * (networkCanvasMetrics.nodeHeight + networkCanvasMetrics.rowGap));
  });

  it('centers a single occupied lane in bounds without overlapping nodes', () => {
    const leftovers = Array.from({ length: 9 }, (_, index) => node(`log-${index}`, 'container_log'));
    const points = layoutNetworkNodes(leftovers, 900, 600);

    expect(points.get('log-0')).toMatchObject({ x: 450, y: 72, width: 260, height: 52 });
    expect(points.get('log-7')?.y).toBeLessThan(points.get('log-8')!.y);
  });

  it('keeps at least a 180px minimum node width on a narrow canvas', () => {
    const points = layoutNetworkNodes(
      [node('pve', 'pve'), node('host-a', 'physical_host'), node('ip-1', 'ip_address')],
      300,
      460,
    );

    expect(points.get('host-a')?.width).toBe(180);
  });
});

describe('hitNetworkNode', () => {
  const points = new Map<string, NetworkPoint>([
    ['host-a', { x: 150, y: 72, width: 200, height: 52 }],
    ['vm-1', { x: 450, y: 72, width: 200, height: 52 }],
  ]);

  it('is inclusive on every node boundary', () => {
    expect(hitNetworkNode(points, 150, 72)).toBe('host-a');
    expect(hitNetworkNode(points, 50, 46)).toBe('host-a');
    expect(hitNetworkNode(points, 250, 98)).toBe('host-a');
    expect(hitNetworkNode(points, 350, 46)).toBe('vm-1');
  });

  it('returns undefined outside every node or for an empty layout', () => {
    expect(hitNetworkNode(points, 49, 72)).toBeUndefined();
    expect(hitNetworkNode(points, 150, 45)).toBeUndefined();
    expect(hitNetworkNode(points, 300, 72)).toBeUndefined();
    expect(hitNetworkNode(new Map(), 150, 72)).toBeUndefined();
  });

  it('returns the first inserted node when two points overlap', () => {
    const overlapping = new Map<string, NetworkPoint>([
      ['first', { x: 100, y: 100, width: 100, height: 50 }],
      ['second', { x: 100, y: 100, width: 100, height: 50 }],
    ]);

    expect(hitNetworkNode(overlapping, 100, 100)).toBe('first');
  });
});

describe('network camera math', () => {
  const points = new Map<string, NetworkPoint>([
    ['a', { x: 100, y: 100, width: 200, height: 50 }],
    ['b', { x: 700, y: 500, width: 200, height: 50 }],
  ]);

  it('computes graph bounds including node half-extents', () => {
    expect(computeNetworkBounds(new Map())).toBeNull();
    expect(computeNetworkBounds(points)).toEqual({
      minX: 0,
      minY: 75,
      maxX: 800,
      maxY: 525,
      width: 800,
      height: 450,
    });
  });

  it('fits graph bounds inside the clipped viewport and preserves cursor anchor on zoom', () => {
    const fitted = fitCameraToBounds(points, 800, 600);
    expect(fitted.zoom).toBeGreaterThanOrEqual(NETWORK_ZOOM_BOUNDS.min);
    expect(fitted.zoom).toBeLessThanOrEqual(1.25);
    const centerScreenY = (400 - 0) * fitted.zoom + fitted.panX;
    expect(centerScreenY).toBeCloseTo(400, 2);
    const topWorldY = 75 * fitted.zoom + fitted.panY;
    expect(topWorldY).toBeGreaterThanOrEqual(NETWORK_HEADER_HEIGHT);

    const anchorX = 320;
    const anchorY = 260;
    const before = screenToWorld(anchorX, anchorY, fitted);
    const zoomed = zoomCameraAtPoint(fitted, anchorX, anchorY, fitted.zoom * 1.5);
    const after = screenToWorld(anchorX, anchorY, zoomed);
    expect(after.x).toBeCloseTo(before.x, 5);
    expect(after.y).toBeCloseTo(before.y, 5);
  });
});
