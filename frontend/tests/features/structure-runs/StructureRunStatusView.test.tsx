import type { ComponentProps } from 'react';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { create } from '@bufbuild/protobuf';
import i18n from '@/i18n';
import { RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import { RunSummarySchema } from '@/gen/proto/meow/structure/query/v1/query_pb';
import { summary as projectSummary } from '@/lib/api/structure-codec';
import { StructureRunStatusView } from '@/features/structure-runs/components/StructureRunStatusView';
import { useStructureRunActions } from '@/features/structure-runs/hooks/use-structure-run-actions';
import type { StructureRunSummary } from '@/types/structureRun';

const requests = vi.hoisted(() => ({ retry: vi.fn(), cancel: vi.fn() }));
vi.mock('@/lib/api/structureRuns', () => ({
  retryStructureRun: requests.retry,
  cancelStructureRun: requests.cancel,
}));
vi.mock('@/features/structure-runs/components/StructureGoalDiagnosticsView', () => ({
  StructureGoalDiagnosticsView: () => null,
}));
vi.mock('@/features/structure-runs/components/StructureLineageView', () => ({ StructureLineageView: () => null }));

type Model = ComponentProps<typeof StructureRunStatusView>['model'];

function run(
  recovery: { stage: string; retryable: boolean; message?: string } | undefined,
  state = RunState.SUCCEEDED,
  canCancel = false,
  canRegenerate = false,
) {
  return projectSummary(
    create(RunSummarySchema, {
      reference: { caseId: 'case-a', runId: 'original-run', attemptId: 'original-attempt', state },
      attemptNumber: 1,
      eventSequence: 7n,
      queryVersion: 'recovery-snapshot',
      targetCount: 0n,
      activityCount: 0n,
      canCancel,
      canRegenerate,
      recoveryFailure: recovery
        ? {
            stage: recovery.stage,
            code: 'saved_output_unavailable',
            message: recovery.message ?? 'The saved import output is unavailable. Restore it and retry this run.',
            retryable: recovery.retryable,
          }
        : undefined,
    }),
  );
}

function Harness({ value }: { value: StructureRunSummary }) {
  const retryKind =
    value.state === 'succeeded' && value.recoveryFailure?.stage === 'publication' && value.recoveryFailure.retryable
      ? 'publication'
      : 'execution';
  const actions = useStructureRunActions(value.caseId, value.runId, value.attemptId, retryKind);
  const model = {
    summary: value,
    loading: false,
    errorText: actions.errorText,
    reloadResults: vi.fn(),
    actions,
    goals: {} as Model['goals'],
    lineage: {} as Model['lineage'],
    targets: [],
    activities: [],
    moreTargets: false,
    moreActivities: false,
    loadingTargets: false,
    loadingActivities: false,
    loadTargets: vi.fn(),
    loadActivities: vi.fn(),
  } satisfies Model;
  return <StructureRunStatusView model={model} expanded={false} onExpandedChange={() => undefined} />;
}

function show(value: StructureRunSummary) {
  const cache = new QueryClient({ defaultOptions: { mutations: { retry: false }, queries: { retry: false } } });
  cache.setQueryData(['structure-run', 'case-a', 'original-run'], value);
  cache.setQueryData(['jobs', 'snapshot', 'case-a'], [{ id: 'original-job', structureRun: value.reference }]);
  const invalidate = vi.spyOn(cache, 'invalidateQueries');
  const rendered = render(
    <QueryClientProvider client={cache}>
      <Harness value={value} />
    </QueryClientProvider>,
  );
  return { ...rendered, cache, invalidate };
}

beforeEach(async () => {
  await i18n.changeLanguage('en');
  requests.retry.mockReset();
  requests.cancel.mockReset();
  requests.retry.mockResolvedValue({
    caseId: 'case-a',
    runId: 'original-run',
    attemptId: 'original-attempt',
    state: 'succeeded',
  });
});
afterEach(cleanup);

describe('saved import recovery controls', () => {
  it('offers cancellation for the backend-authorized empty preparation failure and calls the existing run operation', async () => {
    const view = show(run({ stage: 'preparation', retryable: true }, RunState.INTERRUPTED, true));
    expect(screen.getByRole('alert')).toHaveTextContent('The saved import output is unavailable.');
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() =>
      expect(requests.cancel).toHaveBeenCalledWith({
        caseId: 'case-a',
        runId: 'original-run',
        scope: { scope: { case: 'run', value: {} } },
      }),
    );
    view.cache.clear();
  });

  it.each([RunState.INTERRUPTED, RunState.SUCCEEDED])(
    'does not infer cancellation permission from state or recovery details (%s)',
    (state) => {
      const view = show(run({ stage: 'preparation', retryable: true }, state, false));
      expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
      expect(requests.cancel).not.toHaveBeenCalled();
      view.cache.clear();
    },
  );

  it.each([RunState.QUEUED, RunState.RUNNING])('retains authorized cancellation for an active run (%s)', (state) => {
    const view = show(run(undefined, state, true));
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeEnabled();
    view.cache.clear();
  });
  it('shows the concrete publication failure and retries the original run without creating a new request identity', async () => {
    const view = show(run({ stage: 'publication', retryable: true }));
    expect(screen.getByRole('alert')).toHaveTextContent('The saved import output is unavailable.');
    const retry = screen.getByRole('button', { name: 'Retry publication' });
    fireEvent.click(retry);
    await waitFor(() => expect(requests.retry).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(retry).not.toBeDisabled());
    fireEvent.click(retry);
    await waitFor(() => expect(requests.retry).toHaveBeenCalledTimes(2));
    const first = requests.retry.mock.calls[0][0];
    const repeated = requests.retry.mock.calls[1][0];
    expect(first).toEqual({
      caseId: 'case-a',
      runId: 'original-run',
      scope: { scope: { case: 'run', value: {} } },
      clientRequestKey: expect.any(String),
    });
    expect(first.clientRequestKey).not.toBe('');
    expect(repeated).toEqual(first);
    expect(requests.cancel).not.toHaveBeenCalled();
    expect(view.invalidate).toHaveBeenCalledWith({ queryKey: ['structure-run', 'case-a', 'original-run'] });
    expect(view.invalidate).toHaveBeenCalledWith({ queryKey: ['jobs', 'snapshot', 'case-a'] });
    expect(view.cache.getQueryData(['jobs', 'snapshot', 'case-a'])).toEqual([
      {
        id: 'original-job',
        structureRun: view.cache.getQueryData<StructureRunSummary>(['structure-run', 'case-a', 'original-run'])
          ?.reference,
      },
    ]);
    view.cache.clear();
  });

  it.each([
    ['no recovery failure', undefined],
    ['preparation failure', { stage: 'preparation', retryable: true }],
    ['non-retryable publication', { stage: 'publication', retryable: false }],
  ] as const)('does not offer a successful run retry for %s', (_name, failure) => {
    const view = show(run(failure));
    expect(screen.queryByRole('button', { name: /^Retry/ })).not.toBeInTheDocument();
    expect(requests.retry).not.toHaveBeenCalled();
    view.cache.clear();
  });

  it('offers regeneration only when authorized, using a different key and the displayed attempt', async () => {
    const failure = { stage: 'publication', retryable: true };
    const denied = show(run(failure));
    expect(screen.queryByRole('button', { name: 'Regenerate results' })).not.toBeInTheDocument();
    denied.unmount();
    denied.cache.clear();
    const view = show(run(failure, RunState.SUCCEEDED, false, true));
    const publication = screen.getByRole('button', { name: 'Retry publication' });
    const regenerate = screen.getByRole('button', { name: 'Regenerate results' });
    fireEvent.click(publication);
    await waitFor(() => expect(requests.retry).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(regenerate).toBeEnabled());
    fireEvent.click(regenerate);
    await waitFor(() => expect(requests.retry).toHaveBeenCalledTimes(2));
    const first = requests.retry.mock.calls[0][0];
    const second = requests.retry.mock.calls[1][0];
    expect(first).not.toHaveProperty('regenerateAttemptId');
    expect(second).toMatchObject({ runId: 'original-run', regenerateAttemptId: 'original-attempt' });
    expect(second.clientRequestKey).not.toBe(first.clientRequestKey);
    await waitFor(() => expect(regenerate).toBeEnabled());
    fireEvent.click(regenerate);
    await waitFor(() => expect(requests.retry).toHaveBeenCalledTimes(3));
    expect(requests.retry.mock.calls[2][0]).toEqual(second);
    view.cache.clear();
  });

  it('disables retry until the existing recovery request completes', async () => {
    let complete: (value: unknown) => void = () => undefined;
    requests.retry.mockImplementation(() => new Promise((resolve) => (complete = resolve)));
    const view = show(run({ stage: 'publication', retryable: true }));
    const retry = screen.getByRole('button', { name: 'Retry publication' });
    fireEvent.click(retry);
    await waitFor(() => expect(retry).toBeDisabled());
    fireEvent.click(retry);
    expect(requests.retry).toHaveBeenCalledTimes(1);
    complete({ caseId: 'case-a', runId: 'original-run', attemptId: 'original-attempt', state: 'succeeded' });
    await waitFor(() => expect(retry).not.toBeDisabled());
    view.cache.clear();
  });

  it('keeps failed preparation retryable and renders failure text as text', () => {
    const message = '<img src=x onerror=alert(1)> The original manifest is unavailable.';
    const view = show(run({ stage: 'preparation', retryable: true, message }, RunState.INTERRUPTED));
    expect(screen.getByRole('alert')).toHaveTextContent(message);
    expect(screen.getByRole('button', { name: 'Retry' })).toBeEnabled();
    expect(view.container.querySelector('img')).toBeNull();
    view.cache.clear();
  });
});
