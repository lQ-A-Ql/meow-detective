import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render as renderComponent, screen, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DataSourcesPanel } from '@/features/case/components/DataSourcesPanel';
import { createDataSourcesPanelModel } from '@/features/case/data-sources-panel-model';
import i18n from '@/i18n';
import { StructureRunStatusContainer } from '@/features/structure-runs';
import type { DataSourceSummary } from '@/types/models';
import { structureRunStatus } from '../../../fixtures/structure-run-status';

let queryClient: QueryClient;

beforeEach(() => {
  queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity, gcTime: Infinity } },
  });
  queryClient.setQueryData(['case', 'current'], { id: 'case-run-status' }, { updatedAt: 1 });
  queryClient.setQueryData(
    ['structure-run', 'case-run-status', structureRunStatus.runId, JSON.stringify([0, 1])],
    structureRunStatus,
  );
});

afterEach(() => {
  cleanup();
  queryClient.clear();
});

function render(component: ReactNode) {
  return renderComponent(<QueryClientProvider client={queryClient}>{component}</QueryClientProvider>);
}

const dataSource: DataSourceSummary = {
  id: 'derived-rbd',
  name: 'vm-100-disk-0',
  kind: 'ceph_rbd',
  sourcePath: 'ceph-rbd://cluster/image',
  importedAt: '2026-07-17T00:00:00Z',
  platform: 'linux',
  importState: 'ready',
  structureRun: {
    caseId: 'case-run-status',
    runId: structureRunStatus.runId,
    attemptId: structureRunStatus.attemptId,
    state: structureRunStatus.state,
  },
  catalogVersion: 'catalog-publication-2',
  warnings: [],
  partitions: [],
  linuxRootMounts: [],
};

describe('DataSourcesPanel', () => {
  it('renders the shared processing status and keeps result pages deferred until expansion', () => {
    render(
      <DataSourcesPanel
        model={createDataSourcesPanelModel([dataSource], i18n.t)}
        editingDataSourceId={undefined}
        editingDataSourceName=""
        setEditingDataSourceId={vi.fn()}
        setEditingDataSourceName={vi.fn()}
        onRename={vi.fn()}
        onRequestDelete={vi.fn()}
        renderStructureRun={(runId) => <StructureRunStatusContainer key={runId} runId={runId} />}
      />,
    );

    expect(screen.getByText('处理状态')).toBeInTheDocument();
    expect(screen.getByText('处理失败')).toHaveAttribute('data-slot', 'badge');
    expect(screen.getByText('3 个目标 · 8 项活动')).toBeInTheDocument();
    expect(screen.getByText('处理详情').closest('details')).not.toHaveAttribute('open');
    expect(queryClient.isFetching()).toBe(0);
    for (const key of ['structure-targets', 'structure-activities', 'structure-goals']) {
      const queries = queryClient.getQueryCache().findAll({ queryKey: [key] });
      expect(queries).toHaveLength(1);
      expect(queries[0].state.fetchStatus).toBe('idle');
      expect(queries[0].state.data).toBeUndefined();
    }
  });

  it('does not infer a processing state for a source without a run', () => {
    render(
      <DataSourcesPanel
        model={createDataSourcesPanelModel([{ ...dataSource, structureRun: undefined }], i18n.t)}
        editingDataSourceId={undefined}
        editingDataSourceName=""
        setEditingDataSourceId={vi.fn()}
        setEditingDataSourceName={vi.fn()}
        onRename={vi.fn()}
        onRequestDelete={vi.fn()}
      />,
    );

    expect(screen.getByText(dataSource.name)).toBeInTheDocument();
    expect(screen.queryByText('处理状态')).not.toBeInTheDocument();
    expect(screen.queryByText('处理详情')).not.toBeInTheDocument();
  });

  it('shares the related run status across sources without fetching result pages', () => {
    render(
      <DataSourcesPanel
        model={createDataSourcesPanelModel(
          [dataSource, { ...dataSource, id: 'second-source', name: 'Second source' }],
          i18n.t,
        )}
        editingDataSourceId={undefined}
        editingDataSourceName=""
        setEditingDataSourceId={vi.fn()}
        setEditingDataSourceName={vi.fn()}
        onRename={vi.fn()}
        onRequestDelete={vi.fn()}
        renderStructureRun={(runId) => <StructureRunStatusContainer key={runId} runId={runId} />}
      />,
    );

    expect(screen.getAllByText('处理失败')).toHaveLength(2);
    expect(screen.getAllByText('3 个目标 · 8 项活动')).toHaveLength(2);
    expect(queryClient.getQueryCache().findAll({ queryKey: ['structure-run'] })).toHaveLength(1);
    expect(queryClient.isFetching()).toBe(0);
    expect(queryClient.getQueryCache().findAll({ queryKey: ['structure-targets'] })[0].state.data).toBeUndefined();
    expect(queryClient.getQueryCache().findAll({ queryKey: ['structure-activities'] })[0].state.data).toBeUndefined();
  });

  it('does not render an automatic evidence hash progress row', () => {
    render(
      <DataSourcesPanel
        model={createDataSourcesPanelModel([{ ...dataSource, hashStatus: 'pending' }], i18n.t)}
        editingDataSourceId={undefined}
        editingDataSourceName=""
        setEditingDataSourceId={vi.fn()}
        setEditingDataSourceName={vi.fn()}
        onRename={vi.fn()}
        onRequestDelete={vi.fn()}
      />,
    );

    expect(screen.queryByText('后台计算中')).toBeNull();
    expect(screen.queryByText('42%')).toBeNull();
  });

  it('offers original disk hashing for image and physical disk sources', async () => {
    const onCalculate = vi.fn();
    render(
      <DataSourcesPanel
        model={createDataSourcesPanelModel(
          [{ ...dataSource, id: 'physical-0', kind: 'raw', sourcePath: 'disk.raw' }],
          i18n.t,
        )}
        editingDataSourceId={undefined}
        editingDataSourceName=""
        setEditingDataSourceId={vi.fn()}
        setEditingDataSourceName={vi.fn()}
        onRename={vi.fn()}
        onRequestDelete={vi.fn()}
        onCalculateLogicalDiskDigest={onCalculate}
      />,
    );
    expect(screen.getByText('原始磁盘哈希')).toBeTruthy();
    const panel = screen.getByTestId('physical-disk-hash-physical-0');
    for (const label of ['MD5', 'SHA-1', 'SHA-256', 'SM3']) {
      const button = within(panel).getByRole('button', { name: label });
      expect(button.firstElementChild).toHaveAttribute('aria-hidden', 'true');
      expect(button.lastElementChild).toHaveTextContent(label);
    }
    within(panel).getByRole('button', { name: 'SHA-256' }).click();
    expect(onCalculate).toHaveBeenCalledWith('physical-0', 'sha256');
  });

  it('orders derived sources after their parents and renders the complete parent ownership', () => {
    const root: DataSourceSummary = {
      ...dataSource,
      id: 'root-disk',
      name: 'Evidence Disk',
      kind: 'raw',
      sourcePath: 'disk.raw',
    };
    const derived: DataSourceSummary = {
      ...dataSource,
      id: 'lvm-root',
      name: 'LVM vg0/root',
      kind: 'lvm_logical_volume',
      sourcePath: 'lvm.json',
      derivation: {
        relationKind: 'lvm_logical_volume',
        parents: [{ dataSourceId: root.id, name: root.name, kind: root.kind, revision: 4n }],
      },
    };
    render(
      <DataSourcesPanel
        model={createDataSourcesPanelModel([derived, root], i18n.t)}
        editingDataSourceId={undefined}
        editingDataSourceName=""
        setEditingDataSourceId={vi.fn()}
        setEditingDataSourceName={vi.fn()}
        onRename={vi.fn()}
        onRequestDelete={vi.fn()}
      />,
    );

    const rootNode = screen.getAllByText('Evidence Disk')[0];
    const derivedNode = screen.getByText('LVM vg0/root');
    expect(rootNode.compareDocumentPosition(derivedNode) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const ownership = screen.getByTestId('data-source-derivation-lvm-root');
    expect(ownership).toHaveTextContent('Evidence Disk');
    expect(ownership).toHaveTextContent('派生类型：LVM 逻辑卷');
  });
});
