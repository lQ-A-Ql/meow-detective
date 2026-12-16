import { createElement, type ReactNode } from 'react';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useStructureRunActions } from '@/features/structure-runs/hooks/use-structure-run-actions';

const calls = vi.hoisted(() => ({ retry: vi.fn(), cancel: vi.fn() }));
vi.mock('@/lib/api/structureRuns', () => ({ retryStructureRun: calls.retry, cancelStructureRun: calls.cancel }));

type RetryKind = 'execution' | 'publication';
function setup(kind: RetryKind = 'execution') {
  const cache = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } });
  const wrapper = ({ children }: { children: ReactNode }) =>
    createElement(QueryClientProvider, { client: cache }, children);
  const hook = renderHook(
    ({ kind }: { kind: RetryKind }) => useStructureRunActions('case-a', 'original-run', 'same-attempt', kind),
    {
      wrapper,
      initialProps: { kind },
    },
  );
  return { ...hook, cache };
}
async function retry(hook: ReturnType<typeof setup>) {
  const before = calls.retry.mock.calls.length;
  act(() => hook.result.current.retry());
  await waitFor(() => expect(calls.retry).toHaveBeenCalledTimes(before + 1));
  await waitFor(() => expect(hook.result.current.pending).toBe(false));
}

beforeEach(() => {
  calls.retry.mockReset();
  calls.cancel.mockReset();
  calls.retry.mockResolvedValue({
    caseId: 'case-a',
    runId: 'original-run',
    attemptId: 'same-attempt',
    state: 'succeeded',
  });
});
afterEach(cleanup);

describe('run retry operation kinds', () => {
  it('does not reuse an execution key for publication recovery on the same attempt and selection', async () => {
    const hook = setup();
    await retry(hook);
    await waitFor(() => expect(calls.retry).toHaveBeenCalledTimes(1));
    const execution = calls.retry.mock.calls[0][0];
    hook.rerender({ kind: 'publication' });
    await retry(hook);
    await waitFor(() => expect(calls.retry).toHaveBeenCalledTimes(2));
    const publication = calls.retry.mock.calls[1][0];
    expect(publication).toMatchObject({
      caseId: 'case-a',
      runId: 'original-run',
      scope: { scope: { case: 'run', value: {} } },
    });
    expect(publication.clientRequestKey).not.toBe(execution.clientRequestKey);
    hook.cache.clear();
  });

  it('retains one stable key for each operation kind after unknown responses and ordinary rerenders', async () => {
    calls.retry.mockRejectedValue(new Error('response unavailable'));
    const hook = setup();
    await retry(hook);
    await waitFor(() => expect(calls.retry).toHaveBeenCalledTimes(1));
    const executionKey = calls.retry.mock.calls[0][0].clientRequestKey;
    hook.rerender({ kind: 'execution' });
    await retry(hook);
    await waitFor(() => expect(calls.retry).toHaveBeenCalledTimes(2));
    expect(calls.retry.mock.calls[1][0].clientRequestKey).toBe(executionKey);
    hook.rerender({ kind: 'publication' });
    await retry(hook);
    await waitFor(() => expect(calls.retry).toHaveBeenCalledTimes(3));
    const publicationKey = calls.retry.mock.calls[2][0].clientRequestKey;
    expect(publicationKey).not.toBe(executionKey);
    hook.rerender({ kind: 'publication' });
    await retry(hook);
    await waitFor(() => expect(calls.retry).toHaveBeenCalledTimes(4));
    expect(calls.retry.mock.calls[3][0].clientRequestKey).toBe(publicationKey);
    hook.rerender({ kind: 'execution' });
    await retry(hook);
    await waitFor(() => expect(calls.retry).toHaveBeenCalledTimes(5));
    expect(calls.retry.mock.calls[4][0].clientRequestKey).toBe(executionKey);
    expect(calls.cancel).not.toHaveBeenCalled();
    hook.cache.clear();
  });

  it('invalidates the existing run and original case jobs after either kind without changing their identities', async () => {
    const hook = setup('publication');
    const invalidate = vi.spyOn(hook.cache, 'invalidateQueries');
    const originalJob = {
      id: 'original-job',
      structureRun: { caseId: 'case-a', runId: 'original-run', attemptId: 'same-attempt' },
    };
    hook.cache.setQueryData(['jobs', 'snapshot', 'case-a'], [originalJob]);
    await retry(hook);
    await waitFor(() => expect(calls.retry).toHaveBeenCalledTimes(1));
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ['structure-run', 'case-a', 'original-run'] });
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ['jobs', 'snapshot', 'case-a'] });
    expect(hook.cache.getQueryData(['jobs', 'snapshot', 'case-a'])).toEqual([originalJob]);
    hook.cache.clear();
  });
});
