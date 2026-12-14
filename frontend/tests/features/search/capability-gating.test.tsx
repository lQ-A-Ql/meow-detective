import { renderHook } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { CapabilityMatrix } from '@/types/models';
import { create } from '@bufbuild/protobuf';
import { CapabilityKind, CapabilityState, CapabilityMatrixSchema } from '@/gen/proto/meow/capability/v1/capability_pb';

const mocks = vi.hoisted(() => ({
  matrix: vi.fn<() => CapabilityMatrix | undefined>(),
  search: vi.fn(),
}));

vi.mock('@/features/capability/hooks', () => ({
  useCapabilityMatrix: () => ({ data: mocks.matrix() }),
}));

vi.mock('@/lib/query/case-session', () => ({
  useDataSources: () => ({
    data: [
      { id: 'source-pending', name: 'pending', importState: 'ready', platform: 'windows' },
      { id: 'source-ready', name: 'ready', importState: 'importing', platform: 'windows' },
      { id: 'source-missing', name: 'missing', importState: 'ready', platform: 'windows' },
      { id: 'source-missing-importing', name: 'missing-importing', importState: 'importing', platform: 'windows' },
    ],
  }),
  useCurrentCase: () => ({ data: { id: 'case-a' } }),
}));

vi.mock('@/features/search/use-content-index-model', () => ({
  useContentIndexModel: () => ({ available: false }),
}));

vi.mock('@/features/search/hooks', () => ({
  MAX_LOADED_SEARCH_RESULTS: 5_000,
  useInfiniteSearchResults: (...args: unknown[]) => {
    mocks.search(...args);
    return {
      data: undefined,
      dataUpdatedAt: 0,
      fetchNextPage: vi.fn(),
      hasNextPage: false,
      isError: false,
      isFetchNextPageError: false,
      isFetchingNextPage: false,
      refetch: vi.fn(),
    };
  },
}));

vi.mock('@/features/search/use-search-page-model', () => ({
  useSearchSelection: () => ({ selectedSearchHitId: undefined, setSelectedSearchHitId: vi.fn() }),
}));

vi.mock('@/features/search/use-search-preview-model', () => ({
  useSearchPreviewModel: () => ({ open: false, openHit: vi.fn(), onOpenChange: vi.fn() }),
}));

vi.mock('@/features/files/hooks/use-file-navigation', () => ({
  useFileNavigation: () => ({ jump: vi.fn(), pending: false, errorText: undefined }),
}));

import { useSearchWorkspaceModel } from '@/features/search/use-search-workspace-model';

function wrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return function SearchRouter({ children }: { children: React.ReactNode }) {
    return (
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/search']}>{children}</MemoryRouter>
      </QueryClientProvider>
    );
  };
}

const row = (dataSourceId: string, state: CapabilityMatrix['sources'][number]['state']) => ({
  dataSourceId,
  capability: CapabilityKind.CATALOG,
  state,
  revision: 1n,
  derived: false,
  updatedAt: '2026-11-19T00:00:00Z',
});

describe('useSearchWorkspaceModel capability gating', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('admits catalog-ready sources and excludes pending or missing capability rows', () => {
    mocks.matrix.mockReturnValue(
      create(CapabilityMatrixSchema, {
        sources: [row('source-pending', CapabilityState.PENDING), row('source-ready', CapabilityState.READY)],
      }),
    );
    const { result } = renderHook(() => useSearchWorkspaceModel(), { wrapper: wrapper() });
    expect(result.current.indexSources.map((s) => s.id)).toEqual(['source-ready']);
  });

  it('excludes sources when the capability matrix is absent', () => {
    mocks.matrix.mockReturnValue(undefined);
    const { result } = renderHook(() => useSearchWorkspaceModel(), { wrapper: wrapper() });
    expect(result.current.indexSources.map((s) => s.id)).toEqual([]);
  });
});
