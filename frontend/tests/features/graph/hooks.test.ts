import { createElement } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  getGraphSnapshot: vi.fn(),
  getNodeNeighborhood: vi.fn(),
  queryGraph: vi.fn(),
}));

vi.mock('@/lib/api/graph', () => ({
  getGraphSnapshot: mocks.getGraphSnapshot,
  getNodeNeighborhood: mocks.getNodeNeighborhood,
  queryGraph: mocks.queryGraph,
}));

import { useGraphQuery, useGraphSnapshot, useNodeNeighborhood } from '@/features/graph/hooks';

function createWrapper() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return function Wrapper({ children }: { children: React.ReactNode }) {
    return createElement(QueryClientProvider, { client: queryClient }, children);
  };
}

describe('graph hooks', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.getGraphSnapshot.mockResolvedValue({
      nodeCountByType: { artifact: 1n },
      edgeCountByType: { linked: 1n },
      totalNodes: 1n,
      totalEdges: 1n,
      density: 0.5,
      largestComponentSize: 2n,
      dataSourceCount: 2,
      crossSourceEntityCount: 1n,
      crossSourceEdgeCount: 2n,
      seedIds: ['case:entity:one'],
      projectionBuiltAt: '2026-08-02T00:00:00Z',
    });
    mocks.getNodeNeighborhood.mockResolvedValue({
      center: 'n1',
      nodes: [{ id: 'n1', kind: 'artifact' }],
      edges: [],
    });
    mocks.queryGraph.mockResolvedValue({
      nodes: [{ id: 'n1' }],
      edges: [],
      nodeCount: 1,
      edgeCount: 0,
      truncated: false,
      maxDepthReached: 0,
      dataSourceIds: ['source-1'],
    });
  });

  it('fetches graph snapshot when caseId is provided', async () => {
    const { result } = renderHook(() => useGraphSnapshot('case-1'), {
      wrapper: createWrapper(),
    });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(mocks.getGraphSnapshot).toHaveBeenCalledTimes(1);
    expect(result.current.data).toBeDefined();
    expect(result.current.data!.totalNodes).toBe(1n);
  });

  it('does not fetch graph snapshot when caseId is empty', () => {
    const { result } = renderHook(() => useGraphSnapshot(''), {
      wrapper: createWrapper(),
    });

    expect(result.current.fetchStatus).toBe('idle');
    expect(mocks.getGraphSnapshot).not.toHaveBeenCalled();
  });

  it('fetches graph query results when startIds are provided', async () => {
    const query = { startIds: ['n1'], maxDepth: 2, edgeTypes: ['references' as const] };
    const { result } = renderHook(() => useGraphQuery(query, 'case-1'), {
      wrapper: createWrapper(),
    });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(mocks.queryGraph).toHaveBeenCalledWith('case-1', query);
  });

  it('does not fetch graph query when startIds is empty', () => {
    const query = { startIds: [], maxDepth: 2, edgeTypes: [] };
    const { result } = renderHook(() => useGraphQuery(query, 'case-1'), {
      wrapper: createWrapper(),
    });

    expect(result.current.fetchStatus).toBe('idle');
    expect(mocks.queryGraph).not.toHaveBeenCalled();
  });

  it('fetches node neighborhood with default depth', async () => {
    const { result } = renderHook(() => useNodeNeighborhood('n1', undefined, 'case-1'), {
      wrapper: createWrapper(),
    });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(mocks.getNodeNeighborhood).toHaveBeenCalledWith('case-1', 'n1', 1);
  });
});
