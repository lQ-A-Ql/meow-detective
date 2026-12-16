import { createElement, type ReactNode } from 'react';
import { act, cleanup, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { eventBus } from '@/lib/events/bus';
import { useImportDataSource } from '@/features/import/hooks/use-import-data-source';

const mocks = vi.hoisted(() => ({
  importDataSource: vi.fn(),
  currentCase: { data: { id: 'case-a' } },
  toast: vi.fn(),
  setDrawerOpen: vi.fn(),
}));
vi.mock('sonner', () => ({ toast: { error: mocks.toast } }));
vi.mock('@/stores/ui-store', () => ({ useUiStore: { getState: () => ({ setDrawerOpen: mocks.setDrawerOpen }) } }));
vi.mock('@/lib/api/imports', () => ({ importDataSource: mocks.importDataSource }));
vi.mock('@/lib/query/case-session', () => ({ useCurrentCase: () => mocks.currentCase }));
vi.mock('@/features/jobs', () => ({ expectJobsSnapshotActivity: vi.fn() }));
vi.mock('@/lib/query/cache-invalidation', () => ({ invalidateImportProjectionQueries: vi.fn() }));

function setup() {
  const cache = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } });
  const wrapper = ({ children }: { children: ReactNode }) =>
    createElement(QueryClientProvider, { client: cache }, children);
  return { ...renderHook(() => useImportDataSource(), { wrapper }), cache };
}
const request = { sourcePath: 'D:/evidence/disk.raw', platform: 'linux' as const, profile: 'host' };

beforeEach(() => {
  mocks.currentCase.data.id = 'case-a';
  mocks.importDataSource.mockReset();
  mocks.toast.mockReset();
  mocks.setDrawerOpen.mockReset();
  mocks.importDataSource.mockResolvedValue({
    caseId: 'case-a',
    runId: 'accepted-run',
    attemptId: 'attempt',
    state: 'queued',
  });
});
afterEach(cleanup);

describe('import request operation identity', () => {
  it('retains a fallback key after an unknown response and clears it after known acceptance', async () => {
    mocks.importDataSource.mockRejectedValueOnce(new Error('response lost'));
    const hook = setup();
    await act(async () => {
      await expect(hook.result.current.mutateAsync(request)).rejects.toThrow('response lost');
    });
    await act(async () => {
      await hook.result.current.mutateAsync({ ...request });
    });
    expect(mocks.importDataSource.mock.calls[0][0].clientRequestKey).toEqual(
      mocks.importDataSource.mock.calls[1][0].clientRequestKey,
    );
    await act(async () => {
      await hook.result.current.mutateAsync(request);
    });
    expect(mocks.importDataSource.mock.calls[2][0].clientRequestKey).not.toEqual(
      mocks.importDataSource.mock.calls[1][0].clientRequestKey,
    );
    expect(mocks.importDataSource.mock.calls.map(([value]) => value.caseId)).toEqual(['case-a', 'case-a', 'case-a']);
    hook.cache.clear();
  });

  it.each([
    { sourcePath: 'D:/evidence/other.raw' },
    { platform: 'windows' as const },
    { sourceKind: 'linuxEvidenceSet' as const },
    { profile: 'another-host' },
  ])('assigns another key when an unknown request changes input %j', async (change) => {
    mocks.importDataSource.mockRejectedValue(new Error('unknown response'));
    const hook = setup();
    await act(async () => {
      await expect(hook.result.current.mutateAsync(request)).rejects.toThrow('unknown response');
    });
    await act(async () => {
      await expect(hook.result.current.mutateAsync({ ...request, ...change })).rejects.toThrow('unknown response');
    });
    expect(mocks.importDataSource.mock.calls[1][0].clientRequestKey).not.toEqual(
      mocks.importDataSource.mock.calls[0][0].clientRequestKey,
    );
    hook.cache.clear();
  });

  it('preserves an explicit wizard operation key across unknown and successful responses', async () => {
    mocks.importDataSource.mockRejectedValueOnce(new Error('response lost'));
    const hook = setup();
    const explicit = { ...request, clientRequestKey: 'wizard-operation-key' };
    await act(async () => {
      await expect(hook.result.current.mutateAsync(explicit)).rejects.toThrow('response lost');
    });
    await act(async () => {
      await hook.result.current.mutateAsync(explicit);
    });
    expect(mocks.importDataSource.mock.calls.map(([value]) => value.clientRequestKey)).toEqual([
      'wizard-operation-key',
      'wizard-operation-key',
    ]);
    hook.cache.clear();
  });

  it('treats accepted preparation failure as the original request, exposes the reason and starts a fresh fallback only for a new action', async () => {
    const failure = {
      code: 'manifest_conflict',
      message: 'The import manifest conflicts with existing evidence.',
      retryable: true,
    };
    mocks.importDataSource.mockResolvedValue({
      caseId: 'case-a',
      runId: 'original-run',
      attemptId: 'attempt',
      state: 'interrupted',
      jobId: 'original-job',
      preparationFailure: failure,
    });
    const hook = setup();
    let result: unknown;
    await act(async () => {
      result = await hook.result.current.mutateAsync(request);
    });
    expect(result).toMatchObject({ runId: 'original-run', jobId: 'original-job', preparationFailure: failure });
    expect(hook.result.current.isError).toBe(false);
    expect(mocks.toast).toHaveBeenCalledWith(failure.message);
    expect(mocks.setDrawerOpen).toHaveBeenCalledWith(true);
    await act(async () => {
      await hook.result.current.mutateAsync(request);
    });
    expect(mocks.importDataSource.mock.calls[1][0].clientRequestKey).not.toBe(
      mocks.importDataSource.mock.calls[0][0].clientRequestKey,
    );
    hook.cache.clear();
  });

  it('shows an input/settings conflict without silently generating a replacement operation', async () => {
    const error = {
      code: 'IMPORT_INPUT_CHANGED',
      category: 'validation',
      message: 'Import settings or input changed; close the dialog and confirm a new import operation.',
      recoverable: true,
    };
    mocks.importDataSource.mockRejectedValue(error);
    const hook = setup();
    await act(async () => {
      await expect(hook.result.current.mutateAsync(request)).rejects.toEqual(error);
    });
    await act(async () => {
      await expect(hook.result.current.mutateAsync(request)).rejects.toEqual(error);
    });
    expect(mocks.toast).toHaveBeenLastCalledWith(error.message);
    expect(mocks.importDataSource.mock.calls[1][0].clientRequestKey).toBe(
      mocks.importDataSource.mock.calls[0][0].clientRequestKey,
    );
    expect(mocks.importDataSource).toHaveBeenCalledTimes(2);
    hook.cache.clear();
  });

  it('resets a fallback key on reopening the same case while ignoring ordinary query renders', async () => {
    mocks.importDataSource.mockRejectedValue(new Error('unknown response'));
    const hook = setup();
    await act(async () => {
      await expect(hook.result.current.mutateAsync(request)).rejects.toThrow('unknown response');
    });
    const first = mocks.importDataSource.mock.calls[0][0].clientRequestKey;
    hook.rerender();
    await act(async () => {
      await expect(hook.result.current.mutateAsync(request)).rejects.toThrow('unknown response');
    });
    expect(mocks.importDataSource.mock.calls[1][0].clientRequestKey).toBe(first);
    act(() =>
      eventBus.publishEvent({
        eventId: 'reopened-same-case',
        topic: 'case-opened',
        ts: '2026-12-16T00:00:00Z',
        payload: { caseId: 'case-a' },
      }),
    );
    await act(async () => {
      await expect(hook.result.current.mutateAsync(request)).rejects.toThrow('unknown response');
    });
    expect(mocks.importDataSource.mock.calls[2][0].clientRequestKey).not.toBe(first);
    hook.cache.clear();
  });

  it('does not let an old response clear a newer unresolved operation key', async () => {
    let finishOld: (value: unknown) => void = () => undefined;
    mocks.importDataSource.mockImplementationOnce(() => new Promise((resolve) => (finishOld = resolve)));
    mocks.importDataSource.mockRejectedValue(new Error('new response lost'));
    const hook = setup();
    let oldRequest: Promise<unknown> = Promise.resolve();
    act(() => {
      oldRequest = hook.result.current.mutateAsync(request);
    });
    await act(async () => {
      await expect(hook.result.current.mutateAsync({ ...request, sourcePath: 'D:/evidence/new.raw' })).rejects.toThrow(
        'new response lost',
      );
    });
    const newKey = mocks.importDataSource.mock.calls[1][0].clientRequestKey;
    await act(async () => {
      finishOld({ caseId: 'case-a', runId: 'old-run', attemptId: 'attempt', state: 'queued', jobId: 'old-job' });
      await oldRequest;
    });
    await act(async () => {
      await expect(hook.result.current.mutateAsync({ ...request, sourcePath: 'D:/evidence/new.raw' })).rejects.toThrow(
        'new response lost',
      );
    });
    expect(mocks.importDataSource.mock.calls[2][0].clientRequestKey).toBe(newKey);
    hook.cache.clear();
  });

  it('does not revive a pending operation key after switching cases away and back', async () => {
    mocks.importDataSource.mockRejectedValue(new Error('unknown response'));
    const hook = setup();
    await act(async () => {
      await expect(hook.result.current.mutateAsync(request)).rejects.toThrow('unknown response');
    });
    mocks.currentCase.data.id = 'case-b';
    hook.rerender();
    mocks.currentCase.data.id = 'case-a';
    hook.rerender();
    await act(async () => {
      await expect(hook.result.current.mutateAsync(request)).rejects.toThrow('unknown response');
    });
    expect(mocks.importDataSource.mock.calls[1][0].clientRequestKey).not.toEqual(
      mocks.importDataSource.mock.calls[0][0].clientRequestKey,
    );
    hook.cache.clear();
  });
});
