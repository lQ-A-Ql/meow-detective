import { act, renderHook } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  openPreview: vi.fn(),
  search: vi.fn(),
  setSelected: vi.fn(),
  jump: vi.fn(),
  closePreview: vi.fn(),
}));

vi.mock('@/lib/query/case-session', () => ({
  useDataSources: () => ({ data: [] }),
  useCurrentCase: () => ({ data: { id: 'case-a' } }),
}));

vi.mock('@/features/search/use-content-index-model', () => ({ useContentIndexModel: () => ({ available: false }) }));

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
  useSearchSelection: () => ({
    selectedSearchHitId: undefined,
    setSelectedSearchHitId: mocks.setSelected,
  }),
}));

vi.mock('@/features/search/use-search-preview-model', () => ({
  useSearchPreviewModel: () => ({
    open: false,
    openHit: mocks.openPreview,
    onOpenChange: mocks.closePreview,
  }),
}));
vi.mock('@/features/files/hooks/use-file-navigation', () => ({
  useFileNavigation: () => ({ jump: mocks.jump, pending: false, errorText: undefined }),
}));

import { useSearchWorkspaceModel } from '@/features/search/use-search-workspace-model';
import { fileReferenceKey } from '@/lib/evidence-reference';
import { fileReference } from '../../support/evidence-reference';

function wrapper(initialEntry = '/search') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return function SearchRouter({ children }: { children: React.ReactNode }) {
    return (
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[initialEntry]}>{children}</MemoryRouter>
      </QueryClientProvider>
    );
  };
}

describe('useSearchWorkspaceModel', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.clearAllMocks();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('hydrates the initial filename query from the URL', () => {
    const { result } = renderHook(() => useSearchWorkspaceModel(), {
      wrapper: wrapper('/search?q=report.7z'),
    });

    expect(result.current.queryInput).toBe('report.7z');
    expect(result.current.activeQuery).toBe('report.7z');
    expect(mocks.search).toHaveBeenLastCalledWith(
      'case-a',
      'report.7z',
      100,
      expect.objectContaining({ sortKey: 'name', sortDirection: 'asc' }),
    );
  });

  it('debounces and trims filename input for 180 milliseconds', () => {
    const { result } = renderHook(() => useSearchWorkspaceModel(), {
      wrapper: wrapper('/search?q=alpha'),
    });

    act(() => result.current.setQueryInput('  beta  '));
    expect(result.current.activeQuery).toBe('alpha');
    act(() => vi.advanceTimersByTime(179));
    expect(result.current.activeQuery).toBe('alpha');
    act(() => vi.advanceTimersByTime(1));
    expect(result.current.activeQuery).toBe('beta');
    expect(mocks.search).toHaveBeenLastCalledWith(
      'case-a',
      'beta',
      100,
      expect.objectContaining({ sortKey: 'name', sortDirection: 'asc' }),
    );
  });

  it('applies file filters immediately without changing the active query', () => {
    const { result } = renderHook(() => useSearchWorkspaceModel(), {
      wrapper: wrapper('/search?q=evidence'),
    });

    act(() => result.current.setOption('entryType', 'directory'));
    expect(result.current.activeQuery).toBe('evidence');
    expect(result.current.options.entryType).toBe('directory');
    expect(mocks.search).toHaveBeenLastCalledWith(
      'case-a',
      'evidence',
      100,
      expect.objectContaining({ entryType: 'directory' }),
    );
  });

  it('preserves extension separators while applying normalized filters', () => {
    const { result } = renderHook(() => useSearchWorkspaceModel(), {
      wrapper: wrapper('/search?q=evidence'),
    });

    act(() => result.current.setExtensionInput('.txt; log,'));

    expect(result.current.extensionInput).toBe('.txt; log,');
    expect(result.current.options.extensions).toEqual([]);
    act(() => vi.advanceTimersByTime(180));
    expect(result.current.options.extensions).toEqual(['txt', 'log']);
  });

  it('opens the preview dialog on a single click and lets a double click locate instead', () => {
    const { result } = renderHook(() => useSearchWorkspaceModel(), {
      wrapper: wrapper('/search?q=evidence'),
    });
    const hit = {
      evidenceRef: fileReference('source-1', 'file-1'),
      matchSource: 'filename',
      matchedSources: ['filename'],
      dataSourceId: 'source-1',
      dataSourceName: '检材2.E01',
      name: 'report.txt',
      path: 'Users/alice/report.txt',
      entryType: 'file',
      extension: 'txt',
      deleted: false,
      hidden: false,
      system: false,
      encrypted: false,
    };

    expect(mocks.openPreview).not.toHaveBeenCalled();
    act(() => result.current.onHitRowClick(hit));
    expect(mocks.setSelected).toHaveBeenCalledWith(fileReferenceKey(hit.evidenceRef));
    // The dialog waits out the double-click window so a locate is still possible.
    expect(mocks.openPreview).not.toHaveBeenCalled();
    act(() => vi.advanceTimersByTime(219));
    expect(mocks.openPreview).not.toHaveBeenCalled();
    act(() => vi.advanceTimersByTime(1));
    expect(mocks.openPreview).toHaveBeenCalledWith(hit);
  });

  it('cancels the pending single-click preview when the row is located instead', () => {
    const { result } = renderHook(() => useSearchWorkspaceModel(), {
      wrapper: wrapper('/search?q=evidence'),
    });
    const hit = {
      evidenceRef: fileReference('source-1', 'file-2'),
      matchSource: 'filename',
      matchedSources: ['filename'],
      dataSourceId: 'source-1',
      dataSourceName: '检材2.E01',
      name: 'secret.txt',
      path: 'Users/alice/secret.txt',
      entryType: 'file',
      extension: 'txt',
      deleted: false,
      hidden: false,
      system: false,
      encrypted: false,
    };

    act(() => result.current.onHitRowClick(hit));
    act(() => result.current.jumpToFile(hit));
    act(() => vi.advanceTimersByTime(500));

    expect(mocks.openPreview).not.toHaveBeenCalled();
    expect(mocks.closePreview).toHaveBeenCalledWith(false);
    expect(mocks.jump).toHaveBeenCalledWith(hit.evidenceRef);
  });
});
