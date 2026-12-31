import { create } from '@bufbuild/protobuf';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, fireEvent, render, renderHook, screen } from '@testing-library/react';
import type { ReactNode } from 'react';
import { MemoryRouter, useLocation } from 'react-router';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { InfrastructureContainer } from '@/features/infrastructure';
import { ClusterSnapshots } from '@/features/infrastructure/components/ClusterSnapshots';
import { useClusterWorkspaceModel } from '@/features/infrastructure/model/use-cluster-workspace-model';
import { useStorageWorkspace } from '@/features/infrastructure/model/use-storage-workspace';
import { useTimelineWorkspaceModel } from '@/features/timeline/use-timeline-workspace-model';
import { SourceCaptureRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';
import {
  ClusterSnapshotPageSchema,
  InfrastructureGraphSchema,
  StorageObjectPageSchema,
} from '@/gen/proto/meow/infrastructure/v1/graph_pb';
import i18n from '@/i18n';
import type { DataSourceSummary } from '@/types/models';

let client: QueryClient;

function disk(caseId: string): DataSourceSummary {
  return {
    id: 'disk',
    name: 'Disk',
    kind: 'raw',
    platform: 'linux',
    sourcePath: 'disk.raw',
    importedAt: '2026-12-01T00:00:00Z',
    warnings: [],
    partitions: [],
    linuxRootMounts: [],
    capture: create(SourceCaptureRefSchema, {
      source: { caseId, sourceId: 'disk', revision: 1n },
      acquisitionId: 'physical',
    }),
  };
}

function wrapper({ children }: { children: ReactNode }) {
  return (
    <MemoryRouter>
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    </MemoryRouter>
  );
}

beforeEach(() => {
  client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(['case', 'current'], { id: 'a' });
  for (const id of ['a', 'b']) {
    client.setQueryData(['case', 'data-sources', id], [disk(id)]);
    client.setQueryData(['infrastructure', 'batches', id], []);
    client.setQueryData(['infrastructure', 'graph', id], create(InfrastructureGraphSchema));
    const snapshot = create(ClusterSnapshotPageSchema, {
      snapshots: [
        {
          id: 'shared-id',
          name: `Cluster ${id}`,
          kind: 'pve',
          current: true,
          relations: [
            {
              sourceId: 'host',
              targetId: 'vm',
              sourceLabel: 'Host',
              targetLabel: 'VM',
              role: 'hosts',
              confidence: 'candidate',
              storageVersion: 'volume',
            },
          ],
        },
      ],
      nextSequence: 1n,
    });
    client.setQueryData(['infrastructure', 'cluster-snapshots', id, false], {
      pages: [snapshot],
      pageParams: [undefined],
    });
    for (const history of [false, true]) {
      client.setQueryData(['infrastructure', 'storage-objects', id, history, history ? 'volume' : undefined], {
        pages: [create(StorageObjectPageSchema)],
        pageParams: [undefined],
      });
    }
  }
});

afterEach(() => {
  cleanup();
  client.clear();
});

it('carries the selected graph batch into the timeline and clears it for all sources', () => {
  const batchId = 'case-a/host+1';
  client.setQueryData(['infrastructure', 'batches', 'a'], [{ batchId, name: 'Host' }]);
  client.setQueryData(['infrastructure', 'batch', 'a', batchId], { batchId, sourceIds: ['disk'] });
  client.setQueryData(['capability', 'matrix', 'a'], { sources: [] });
  client.setQueryData(['timeline', 'a', 'projection-status'], { state: 'complete', sources: [] });
  for (const scope of [null, batchId]) {
    const totalEvents = scope ? 2 : 5;
    client.setQueryData(['timeline', 'a', 'facets', scope, null, null, null, 60], { totalEvents });
    client.setQueryData(['timeline', 'a', 'events', scope, 0, 200, null, null, null, 'infinite'], {
      pages: [{ items: [{ id: scope ?? 'all' }] }],
      pageParams: [undefined],
    });
  }
  const { result } = renderHook(
    () => ({ model: useClusterWorkspaceModel('a'), location: useLocation(), timeline: useTimelineWorkspaceModel() }),
    { wrapper },
  );
  act(() => result.current.model.selectBatch(batchId));
  act(() => result.current.model.openTimeline());
  expect(result.current.location.pathname).toBe('/timeline');
  expect(new URLSearchParams(result.current.location.search).get('batchId')).toBe(batchId);
  expect(result.current.timeline.totalEvents).toBe(2);
  expect(result.current.timeline.tableEvents.map((event) => event.id)).toEqual([batchId]);
  act(() => result.current.timeline.showAllSources());
  expect(result.current.timeline.totalEvents).toBe(5);
  expect(result.current.timeline.tableEvents.map((event) => event.id)).toEqual(['all']);
  act(() => result.current.model.selectBatch('all'));
  act(() => result.current.model.openTimeline());
  expect(result.current.location.search).toBe('');
});

it('clears storage and review drafts on case change even when both cases reuse identifiers', async () => {
  render(<InfrastructureContainer />, { wrapper });
  fireEvent.click(screen.getByText(i18n.t('clusterSnapshots.title')));
  fireEvent.click(screen.getByText('Cluster a'));
  fireEvent.click(screen.getByText('Host'));
  fireEvent.change(screen.getByLabelText(i18n.t('clusterSnapshots.actor')), { target: { value: 'Analyst A' } });
  fireEvent.change(screen.getByLabelText(i18n.t('clusterSnapshots.reason')), { target: { value: 'Case A' } });
  fireEvent.click(screen.getByText(i18n.t('clusterSnapshots.openVersion')));
  expect(screen.getByText(i18n.t('storageWorkspace.allVersions'))).toBeInTheDocument();
  fireEvent.click(screen.getByRole('checkbox', { name: /Disk/ }));
  fireEvent.click(screen.getByText(i18n.t('storageWorkspace.addRange')));
  expect(screen.getByLabelText(i18n.t('storageTrace.start'))).toBeInTheDocument();

  for (const id of ['b', 'a']) {
    act(() => {
      client.setQueryData(['case', 'current'], { id });
    });
    await screen.findByLabelText(i18n.t('clusterWorkspace.search'));
    fireEvent.click(screen.getByText(i18n.t('storageWorkspace.title')));
    expect(screen.getByRole('checkbox', { name: /Disk/ })).not.toBeChecked();
    expect(screen.getByRole('checkbox', { name: i18n.t('storageWorkspace.history') })).not.toBeChecked();
    expect(screen.queryByText(i18n.t('storageWorkspace.allVersions'))).not.toBeInTheDocument();
    fireEvent.click(screen.getByText(i18n.t('clusterSnapshots.title')));
    expect(screen.queryByText('Host')).not.toBeInTheDocument();
    fireEvent.click(screen.getByText(`Cluster ${id}`));
    fireEvent.click(screen.getByText('Host'));
    expect(screen.getByLabelText(i18n.t('clusterSnapshots.actor'))).toHaveValue('');
    expect(screen.getByLabelText(i18n.t('clusterSnapshots.reason'))).toHaveValue('');
  }
});

it('disables the next snapshot page button during a page request', () => {
  const { result } = renderHook(() => useClusterWorkspaceModel('a'), { wrapper });
  const model = result.current.snapshots;
  const view = render(<ClusterSnapshots model={model} />);
  const more = screen.getByRole('button', { name: i18n.t('storageWorkspace.more') });
  expect(more).toBeEnabled();
  view.rerender(<ClusterSnapshots model={{ ...model, fetchingMore: true }} />);
  expect(more).toBeDisabled();
});

it('uses the source ID when the name index has no entry', () => {
  const { result } = renderHook(() => useStorageWorkspace('a', [disk('a')], new Map(), false), { wrapper });
  expect(result.current.rows[0].name).toBe('disk');
});
