import { createElement } from 'react';
import { toast } from 'sonner';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  getCurrentCase: vi.fn(),
  getDataSources: vi.fn(),
  deleteCase: vi.fn(),
  deleteDataSource: vi.fn(),
  renameDataSource: vi.fn(),
  openCase: vi.fn(),
}));

vi.mock('@/lib/api/case', () => ({
  getCurrentCase: mocks.getCurrentCase,
  deleteCase: mocks.deleteCase,
  createCase: vi.fn(),
  openCase: mocks.openCase,
  closeCase: vi.fn(),
  renameDataSource: mocks.renameDataSource,
  deleteDataSource: mocks.deleteDataSource,
  removeCaseFromList: vi.fn(),
  getCaseMetrics: vi.fn(),
  getRecentCases: vi.fn(),
  getRecentObjects: vi.fn(),
  getDataSources: mocks.getDataSources,
}));

vi.mock('sonner', () => ({
  toast: { error: vi.fn(), success: vi.fn(), warning: vi.fn() },
}));

import {
  useCurrentCase,
  useDataSources,
  useDeleteCase,
  useDeleteDataSource,
  useOpenCase,
  useRenameDataSource,
} from '@/features/case/hooks';

function createQueryClient() {
  return new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
}

function createWrapper(queryClient = createQueryClient()) {
  return function Wrapper({ children }: { children: React.ReactNode }) {
    return createElement(QueryClientProvider, { client: queryClient }, children);
  };
}

describe('case hooks', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  describe('useCurrentCase', () => {
    it('fetches current case with the correct query key', async () => {
      const fakeCase = { id: 'case-1', name: 'Test Case' };
      mocks.getCurrentCase.mockResolvedValue(fakeCase);

      const { result } = renderHook(() => useCurrentCase(), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(result.current.data).toEqual(fakeCase);
      expect(mocks.getCurrentCase).toHaveBeenCalledTimes(1);
    });

    it('returns null when no case is open', async () => {
      mocks.getCurrentCase.mockResolvedValue(null);

      const { result } = renderHook(() => useCurrentCase(), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(result.current.data).toBeNull();
    });

    it('does not retry on failure', async () => {
      mocks.getCurrentCase.mockRejectedValue(new Error('no case'));

      const { result } = renderHook(() => useCurrentCase(), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isError).toBe(true));
      expect(mocks.getCurrentCase).toHaveBeenCalledTimes(1);
    });
  });

  describe('useDeleteCase', () => {
    it('calls deleteCase API and invalidates all queries on success', async () => {
      mocks.deleteCase.mockResolvedValue('ok');

      const qc = new QueryClient({
        defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
      });
      const invalidateSpy = vi.spyOn(qc, 'invalidateQueries');

      const wrapper = function Wrapper({ children }: { children: React.ReactNode }) {
        return createElement(QueryClientProvider, { client: qc }, children);
      };

      const { result } = renderHook(() => useDeleteCase(), { wrapper });

      await result.current.mutateAsync('/cases/test-case');

      expect(mocks.deleteCase).toHaveBeenCalledWith('/cases/test-case');
      // useDeleteCase calls qc.invalidateQueries() with no args (invalidates all)
      expect(invalidateSpy).toHaveBeenCalledWith();
    });

    it('exposes error state when delete fails', async () => {
      mocks.deleteCase.mockRejectedValue(new Error('permission denied'));

      const { result } = renderHook(() => useDeleteCase(), {
        wrapper: createWrapper(),
      });

      result.current.mutate('/cases/locked-case');

      await waitFor(() => expect(result.current.isError).toBe(true));
      expect(result.current.error).toBeInstanceOf(Error);
      expect((result.current.error as Error).message).toBe('permission denied');
    });
  });

  it('scopes data-source cache entries to the active case id', async () => {
    mocks.getCurrentCase.mockResolvedValue({ id: 'case-1', name: 'Case 1' });
    mocks.getDataSources.mockResolvedValue([]);
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
    });
    const wrapper = function Wrapper({ children }: { children: React.ReactNode }) {
      return createElement(QueryClientProvider, { client: queryClient }, children);
    };

    const { result } = renderHook(() => useDataSources(), { wrapper });
    await waitFor(() => expect(result.current.isSuccess).toBe(true));

    expect(queryClient.getQueryState(['case', 'data-sources', 'case-1'])).toBeDefined();
  });

  it('invalidates the overview after a data source is renamed', async () => {
    mocks.renameDataSource.mockResolvedValue(undefined);
    const queryClient = createQueryClient();
    queryClient.setQueryData(['case', 'current'], { id: 'case-1', name: 'Case 1' });
    mocks.getCurrentCase.mockResolvedValue({ id: 'case-1', name: 'Case 1' });
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries');
    const { result } = renderHook(() => useRenameDataSource(), {
      wrapper: createWrapper(queryClient),
    });

    await result.current.mutateAsync({ dataSourceId: 'ds-1', name: 'Renamed' });

    expect(mocks.renameDataSource).toHaveBeenCalledWith('case-1', 'ds-1', 'Renamed');
    expect(invalidateSpy).toHaveBeenCalledWith({
      queryKey: ['analysis', 'case-overview'],
    });
  });

  it('prefetches the file tree after a case is opened', async () => {
    mocks.openCase.mockResolvedValue({ id: 'case-1', name: 'Test Case' });
    const queryClient = createQueryClient();
    const prefetchSpy = vi.spyOn(queryClient, 'prefetchQuery').mockResolvedValue(undefined);
    const { result } = renderHook(() => useOpenCase(), {
      wrapper: createWrapper(queryClient),
    });

    await result.current.mutateAsync('D:/cases/test');

    expect(prefetchSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        queryKey: ['files', 'tree', 'case-1', false],
        staleTime: 10_000,
      }),
    );
  });

  it.each([false, true])('refreshes deleted source views (cleanup pending: %s)', async (cleanupPending) => {
    mocks.deleteDataSource.mockResolvedValue({ cleanupPending });
    const queryClient = createQueryClient();
    queryClient.setQueryData(['case', 'current'], { id: 'case-1', name: 'Case 1' });
    mocks.getCurrentCase.mockResolvedValue({ id: 'case-1', name: 'Case 1' });
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries');
    const { result } = renderHook(() => useDeleteDataSource(), {
      wrapper: createWrapper(queryClient),
    });

    await result.current.mutateAsync('ds-1');

    expect(mocks.deleteDataSource).toHaveBeenCalledWith('case-1', 'ds-1');
    for (const queryKey of [['analysis'], ['files'], ['graph'], ['capability', 'matrix'], ['emulation']]) {
      expect(invalidateSpy).toHaveBeenCalledWith({ queryKey });
    }
    expect(toast.warning).toHaveBeenCalledTimes(cleanupPending ? 1 : 0);
    expect(toast.error).not.toHaveBeenCalled();
    for (const queryKey of [
      'structure-run',
      'structure-targets',
      'structure-activities',
      'structure-goals',
      'structure-goal-support',
      'structure-target-lineage',
    ]) {
      expect(invalidateSpy).toHaveBeenCalledWith({ queryKey: [queryKey] });
    }
  });
});
