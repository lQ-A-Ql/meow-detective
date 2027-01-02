import { fireEvent, render, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { V3Dashboard } from '@/app/pages/V3Dashboard';

const mocks = vi.hoisted(() => ({
  useCurrentCase: vi.fn(),
  useCaseOverviewSnapshot: vi.fn(),
  useGraphSnapshot: vi.fn(),
  useGraphQuery: vi.fn(),
  useNodeNeighborhood: vi.fn(),
  useProvenanceChain: vi.fn(),
}));

vi.mock('@/lib/query/case-session', () => ({
  useCurrentCase: mocks.useCurrentCase,
}));

vi.mock('@/features/graph/hooks', () => ({
  useGraphSnapshot: mocks.useGraphSnapshot,
  useGraphQuery: mocks.useGraphQuery,
  useNodeNeighborhood: mocks.useNodeNeighborhood,
  useProvenanceChain: mocks.useProvenanceChain,
}));

vi.mock('@/features/analysis/hooks', () => ({
  useCaseOverviewSnapshot: mocks.useCaseOverviewSnapshot,
}));

vi.mock('react-router', () => ({
  useNavigate: () => vi.fn(),
}));

function queryState(data: unknown) {
  return {
    data,
    error: null,
    isError: false,
    isLoading: false,
    isSuccess: true,
    isFetching: false,
    refetch: vi.fn(),
  };
}

describe('V3Dashboard', () => {
  beforeEach(() => {
    vi.clearAllMocks();

    class MockResizeObserver {
      constructor(private cb: ResizeObserverCallback) {}
      observe(_target: Element) {
        this.cb(
          [{ contentRect: { width: 640, height: 420 } } as unknown as ResizeObserverEntry],
          this as unknown as ResizeObserver,
        );
      }
      unobserve() {}
      disconnect() {}
    }
    global.ResizeObserver = MockResizeObserver as unknown as typeof ResizeObserver;

    global.requestAnimationFrame = vi.fn(() => 0);
    mocks.useCurrentCase.mockReturnValue(queryState({ id: 'case-1' }));
    mocks.useCaseOverviewSnapshot.mockReturnValue(
      queryState({
        generatedAt: '2026-06-12T00:00:00Z',
        dataSources: [
          {
            id: 'ds-1',
            name: 'sample.e01',
            kind: 'e01',
            sourcePath: 'E:/cases/sample.e01',
            importedAt: '2026-06-12T00:00:00Z',
            platform: 'windows',
            fileCount: 1234n,
            readerKind: 'ewf',
            warnings: [],
            linuxRootMounts: [],
            partitions: [
              { index: 0, name: 'NTFS', kindLabel: 'Filesystem', status: 'ok', offset: 0n, length: 1073741824n },
            ],
          },
          {
            id: 'ds-2',
            name: 'disk.raw',
            kind: 'raw',
            sourcePath: 'E:/cases/disk.raw',
            importedAt: '2026-06-12T00:00:00Z',
            platform: 'windows',
            fileCount: 567n,
            readerKind: 'raw',
            warnings: [],
            linuxRootMounts: [],
            partitions: [
              { index: 0, name: 'NTFS', kindLabel: 'Filesystem', status: 'ok', offset: 0n, length: 536870912n },
              {
                index: 1,
                name: 'FAT32',
                kindLabel: 'Filesystem',
                status: 'ok',
                offset: 536870912n,
                length: 536870912n,
              },
            ],
          },
        ],
        timelineEventCount: 3200n,
        artifactFamilyCounts: [
          { family: 'LNK', count: 85n },
          { family: 'Prefetch', count: 52n },
          { family: 'EVTX', count: 1200n },
          { family: 'Registry', count: 340n },
        ],
        correlationStatistics: {
          nodeCount: 15,
          edgeCount: 8,
          clusterCount: 7,
          leadCount: 9,
          familyCoverage: [
            {
              family: 'LNK',
              displayName: 'LNK',
              status: 'covered',
              leadCount: 1,
              highConfidenceLeadCount: 1,
              reviewLeadCount: 0,
              clusterCount: 1,
              sampleSignals: ['LNK target path matches file path'],
            },
            {
              family: 'Prefetch',
              displayName: 'Prefetch',
              status: 'missing',
              leadCount: 0,
              highConfidenceLeadCount: 0,
              reviewLeadCount: 0,
              clusterCount: 0,
              sampleSignals: [],
            },
          ],
        },
        platformCoverage: {
          windowsArtifactFamilies: 4,
          linuxArtifactFamilies: 0,
          crossPlatformArtifactFamilies: 0,
          unknownArtifactFamilies: 0,
          totalFamilies: 4,
          windowsFamilies: ['LNK', 'Prefetch', 'EVTX', 'Registry'],
          linuxFamilies: [],
          crossPlatformFamilies: [],
          unknownFamilies: [],
        },
        batchStatus: { activeJobs: 0, completedJobs: 0, failedJobs: 0, queuedJobs: 0, totalJobs: 0 },
      }),
    );
    mocks.useGraphSnapshot.mockReturnValue(
      queryState({
        nodeCountByType: { file: 150n, artifact: 42n, timeline: 255n },
        edgeCountByType: { pathMatch: 38n, timeCorrelation: 15n, parentChild: 147n },
        totalNodes: 392n,
        totalEdges: 277n,
        density: 0.0026,
        largestComponentSize: 180n,
        dataSourceCount: 2,
        crossSourceEntityCount: 1n,
        crossSourceEdgeCount: 2n,
        seedIds: ['case:entity:alice'],
        projectionBuiltAt: '2026-08-02T00:00:00Z',
      }),
    );
    mocks.useGraphQuery.mockReturnValue(
      queryState({
        nodes: [
          { id: 'file-1', nodeType: 'file', label: 'root', summary: 'Root directory' },
          { id: 'art-1', nodeType: 'artifact', label: 'LNK artifact', summary: '' },
        ],
        edges: [
          {
            id: 'edge-1',
            edgeType: 'references',
            sourceId: 'art-1',
            targetId: 'file-1',
            confidence: 0.9,
            provenance: [],
          },
        ],
        nodeCount: 2,
        edgeCount: 1,
        truncated: true,
        maxDepthReached: 2,
        dataSourceIds: ['ds-1', 'ds-2'],
      }),
    );
    mocks.useNodeNeighborhood.mockReturnValue(queryState({ nodes: [], edges: [] }));
    mocks.useProvenanceChain.mockReturnValue(queryState([]));
  });

  it('renders without crashing', () => {
    render(<V3Dashboard />);
    expect(screen.getAllByRole('button', { name: /刷新/ }).length).toBeGreaterThan(0);
  });

  it('shows graph stats section', () => {
    render(<V3Dashboard />);

    expect(screen.getByText('节点总数')).toBeDefined();
    // Stat cards and the embedded graph mini panel share the same snapshot values
    expect(screen.getAllByText('392').length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText('0.0026').length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText('180').length).toBeGreaterThanOrEqual(1);

    expect(screen.getByText('按节点类型')).toBeDefined();
    expect(screen.getByText('按边类型')).toBeDefined();
    expect(screen.getByText('file')).toBeDefined();
    expect(screen.getByText('artifact')).toBeDefined();
    expect(screen.getByText('timeline')).toBeDefined();

    expect(screen.getByText('pathMatch')).toBeDefined();
    expect(screen.getByText('timeCorrelation')).toBeDefined();
    expect(screen.getByText('parentChild')).toBeDefined();
  });

  it('reports a stale graph projection without hiding the last generation', () => {
    mocks.useGraphSnapshot.mockReturnValue(
      queryState({
        nodeCountByType: { file: 150n, artifact: 42n, timeline: 255n },
        edgeCountByType: { pathMatch: 38n },
        totalNodes: 392n,
        totalEdges: 277n,
        density: 0.0026,
        largestComponentSize: 180n,
        dataSourceCount: 2,
        crossSourceEntityCount: 1n,
        crossSourceEdgeCount: 2n,
        seedIds: ['case:entity:alice'],
        projectionStatus: 'stale',
      }),
    );

    render(<V3Dashboard />);

    expect(screen.getByRole('status')).toHaveTextContent('上一完整世代');
    expect(screen.getAllByText('392').length).toBeGreaterThanOrEqual(1);
  });

  it('uses backend-selected case graph seeds and reports a bounded result', () => {
    render(<V3Dashboard />);

    expect(mocks.useGraphQuery).toHaveBeenLastCalledWith(
      expect.objectContaining({
        startIds: ['case:entity:alice'],
        edgeLimit: 600,
      }),
      'case-1',
    );
    expect(screen.getByText('跨源实体')).toBeDefined();
    expect(screen.getByText('跨源关系')).toBeDefined();
    expect(screen.getByText(/当前图窗口已达到节点或关系预算/)).toBeDefined();
  });

  it('does not reinterpret clearing relation types as selecting every type', () => {
    render(<V3Dashboard />);

    fireEvent.click(screen.getAllByRole('button', { name: /清空|清除|重置|关系类型/ })[0]);

    expect(mocks.useGraphQuery).toHaveBeenLastCalledWith(
      expect.objectContaining({ startIds: [], edgeTypes: [] }),
      'case-1',
    );
    expect(screen.getByText('暂无确定性的跨数据源实体关联。')).toBeDefined();
  });

  it('shows data source coverage section', () => {
    render(<V3Dashboard />);

    expect(screen.getByText('源明细')).toBeDefined();
    expect(screen.getByText('sample.e01')).toBeDefined();
    expect(screen.getByText('disk.raw')).toBeDefined();
  });

  it('shows timeline overview section', () => {
    render(<V3Dashboard />);

    expect(screen.getByText(3200n.toLocaleString())).toBeDefined();
  });

  it('shows artifact stats section', () => {
    render(<V3Dashboard />);

    const artifactSection = screen.getAllByText('家族明细')[0].closest('section');
    expect(artifactSection).not.toBeNull();
    expect(within(artifactSection as HTMLElement).getByText('家族明细')).toBeDefined();
    // LNK appears in both artifact family and correlation family coverage
    expect(screen.getAllByText('LNK').length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText('Prefetch').length).toBeGreaterThanOrEqual(1);
  });

  it('shows correlation stats section', () => {
    render(<V3Dashboard />);

    expect(screen.getByText('家族覆盖')).toBeDefined();
    // Covered/Missing status text appears as direct text nodes in status badges
    expect(screen.getAllByText('已覆盖').length).toBeGreaterThan(0);
    expect(screen.getAllByText('缺失').length).toBeGreaterThan(0);
  });

  it('shows platform coverage from the overview snapshot', () => {
    render(<V3Dashboard />);

    expect(screen.getAllByText('Windows').length).toBeGreaterThan(0);
    // Platform "未分类" is zero in this snapshot, so the shared grid folds it and says how many
    // zero metrics it hid instead of rendering a dead tile.
    expect(screen.queryByText('未分类')).toBeNull();
    expect(screen.getAllByText(/其余 .* 项均为 0/).length).toBeGreaterThan(0);
  });

  it('shows file counts for each data source', () => {
    render(<V3Dashboard />);

    expect(screen.getByText('1234 文件')).toBeVisible();
    expect(screen.getByText('567 文件')).toBeVisible();
  });

  it('shows an empty but successfully loaded batch status', () => {
    render(<V3Dashboard />);

    expect(screen.getByText('进行中')).toBeDefined();
    expect(screen.getByText('排队中')).toBeDefined();
  });

  it('shows overview failures as errors instead of zero-valued facts', () => {
    mocks.useCaseOverviewSnapshot.mockReturnValue({
      ...queryState(undefined),
      error: new Error('overview query failed'),
      isError: true,
      isSuccess: false,
    });

    render(<V3Dashboard />);

    expect(screen.getAllByText('overview query failed').length).toBeGreaterThan(1);
    expect(screen.queryByText('当前案件没有数据源。')).toBeNull();
  });

  it('renders ready overview sections while the graph snapshot is still loading', () => {
    mocks.useGraphSnapshot.mockReturnValue({
      ...queryState(undefined),
      isLoading: true,
      isSuccess: false,
      isFetching: true,
    });

    render(<V3Dashboard />);

    expect(screen.getByText('sample.e01')).toBeDefined();
    expect(screen.getByText(3200n.toLocaleString())).toBeDefined();
    expect(screen.queryByText('正在加载总览...')).toBeNull();
  });
});
