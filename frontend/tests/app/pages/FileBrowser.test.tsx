import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FileBrowser } from '@/app/pages/FileBrowser';
import { CAPABILITY_MATRIX_QUERY_KEY } from '@/features/capability/hooks';
import { resetFileTreeExpansion } from '@/features/files/file-tree-expansion-store';
import { useFileNavigationStore } from '@/stores/file-navigation-store';
import type { CapabilityMatrix, DataSourceSummary } from '@/types/models';
import { create } from '@bufbuild/protobuf';
import { CapabilityKind, CapabilityState, CapabilityMatrixSchema } from '@/gen/proto/meow/capability/v1/capability_pb';
import { FileEntryRowSchema, FileTreeNodeSchema, FileJumpContextSchema } from '@/gen/proto/meow/evidence/v1/catalog_pb';
import { FileHandleSchema, FilePreviewKind } from '@/gen/proto/meow/viewer/v1/viewer_pb';
import { EvidenceBindingSchema } from '@/gen/proto/meow/evidence/v1/binding_pb';
import { catalogJump, catalogNode, catalogRow } from '@/lib/api/catalog';
import { fileReference } from '../../support/evidence-reference';

const mocks = vi.hoisted(() => ({
  currentCase: vi.fn(),
  dataSources: vi.fn(),
  fileTree: vi.fn(),
  fileRows: vi.fn(),
  fileChildren: vi.fn(),
  fileJumpContext: vi.fn(),
  fileHandle: vi.fn(),
  fileViewer: vi.fn(),
  textPreview: vi.fn(),
  imagePreview: vi.fn(),
  imageMetadata: vi.fn(() => ({
    data: undefined,
    error: null,
    isLoading: false,
    isSuccess: true,
    isFetching: false,
    refetch: vi.fn(),
  })),
  mediaUrl: vi.fn(),
  documentPreview: vi.fn(),
  ntfsTechnical: vi.fn(),
  extractOpenForFile: vi.fn(),
  navigate: vi.fn(),
  selectionState: {
    selectedDirectoryId: 'root' as string | undefined,
    selectedFileId: 'video-1' as string | undefined,
    selectedFileReference: undefined as { id: string; evidenceRef: ReturnType<typeof fileReference> } | undefined,
    selectedDirectoryReference: undefined as { id: string; evidenceRef: ReturnType<typeof fileReference> } | undefined,
    selectedSearchHitId: undefined as string | undefined,
    selectedTimelineId: undefined as string | undefined,
    selectedArtifactFamily: 'LNK',
    selectedArtifactId: undefined as string | undefined,
    setSelectedDirectoryId: vi.fn(),
    selectFile: vi.fn(),
    setSelectedSearchHitId: vi.fn(),
    selectTimeline: vi.fn(),
    setSelectedArtifactFamily: vi.fn(),
    selectArtifact: vi.fn(),
  },
  uiState: {
    drawerOpen: false,
    viewerTab: 'preview',
    rightPanelTab: 'details',
    fileSortKey: 'name',
    fileSortDirection: 'asc',
    setDrawerOpen: vi.fn(),
    toggleDrawer: vi.fn(),
    setViewerTab: vi.fn(),
    setRightPanelTab: vi.fn(),
    setFileSortKey: vi.fn(),
    toggleFileSortDirection: vi.fn(),
  },
}));

vi.mock('react-router', () => ({
  useNavigate: () => mocks.navigate,
}));

vi.mock('@/lib/query/case-session', () => ({
  useCurrentCase: mocks.currentCase,
  useDataSources: mocks.dataSources,
}));

vi.mock('@/features/files/hooks', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  const overrides: Record<string, unknown> = {
    useFileChildrenPage: mocks.fileChildren,
    useFileChildrenBranches: (
      branches: Array<{ parentId: string; offset: number }>,
      limit: number,
      showHidden: boolean,
      caseId?: string,
    ) => branches.map((branch) => mocks.fileChildren(branch.parentId, branch.offset, limit, showHidden, caseId)),
    useFileJumpContext: mocks.fileJumpContext,
    useFileRowsPage: (reference: ReturnType<typeof fileReference> | undefined, ...args: unknown[]) =>
      mocks.fileRows(reference?.target.case === 'file' ? reference.target.value.fileEntryId : undefined, ...args),
    useFileTree: mocks.fileTree,
    useFileHandle: mocks.fileHandle,
    useFileViewer: mocks.fileViewer,
    useTextPreview: mocks.textPreview,
    useImagePreview: mocks.imagePreview,
    useImageMetadata: mocks.imageMetadata,
    useMediaUrl: mocks.mediaUrl,
    useDocumentPreview: mocks.documentPreview,
    useNtfsTechnicalFile: mocks.ntfsTechnical,
  };
  return { ...actual, ...overrides };
});

vi.mock('@/features/files/hooks/use-file-extraction', () => ({
  useFileExtractionModel: () => ({
    file: undefined,
    formOpen: false,
    resultOpen: false,
    destinationPath: '',
    validationError: undefined,
    error: undefined,
    progress: undefined,
    result: undefined,
    isExtracting: false,
    openForFile: mocks.extractOpenForFile,
    setFormOpen: vi.fn(),
    setResultOpen: vi.fn(),
    setDestinationPath: vi.fn(),
    browseDestination: vi.fn(),
    submit: vi.fn(),
  }),
}));

vi.mock('@/hooks/use-resizable-panel', () => ({
  useResizablePanel: () => ({
    width: 224,
    isResizing: false,
    onResizeStart: vi.fn(),
  }),
}));

vi.mock('@/stores/selection-store', () => {
  const useSelectionStore = Object.assign(
    vi.fn((selector) => selector(mocks.selectionState)),
    {
      getState: () => mocks.selectionState,
      setState: (patch: Record<string, unknown>) => {
        Object.assign(mocks.selectionState, patch);
      },
    },
  );
  return { useSelectionStore };
});

vi.mock('@/stores/ui-store', () => ({
  useUiStore: vi.fn((selector) => selector(mocks.uiState)),
}));

vi.mock('@/components/viewers/VideoViewer', () => ({
  VideoViewer: ({ src, fileName }: { src: string; fileName?: string }) => (
    <div data-testid="video-viewer">
      video:{fileName}:{src}
    </div>
  ),
}));

vi.mock('@/components/viewers/AudioViewer', () => ({
  AudioViewer: ({ src, fileName }: { src: string; fileName?: string }) => (
    <div data-testid="audio-viewer">
      audio:{fileName}:{src}
    </div>
  ),
}));

function queryState(data: unknown) {
  return {
    data,
    error: null,
    isLoading: false,
    isSuccess: true,
    isFetching: false,
    refetch: vi.fn(),
  };
}

const rootTree = [
  catalogNode(
    create(FileTreeNodeSchema, {
      id: 'root',
      name: 'Root',
      depth: 0,
      hasChildren: true,
      expanded: true,
      hidden: false,
      system: false,
      deleted: false,
      evidenceRef: fileReference('source', 'root', 'case-1'),
    }),
  ),
];

const videoFile = catalogRow(
  create(FileEntryRowSchema, {
    id: 'video-1',
    parentId: 'root',
    path: '/evidence/video.mp4',
    name: 'video.mp4',
    entryType: 'file' as const,
    size: 8_000_000n,
    ext: 'mp4',
    deleted: false,
    hidden: false,
    system: false,
    evidenceRef: fileReference('source', 'video-1', 'case-1'),
  }),
);

const deletedFile = {
  ...videoFile,
  id: 'deleted-1',
  path: '/evidence/old.docx',
  name: 'old.docx',
  ext: 'docx',
  deleted: true,
  evidenceRef: fileReference('source', 'deleted-1', 'case-1'),
};

const hiddenFile = {
  ...videoFile,
  id: 'hidden-1',
  path: '/evidence/System Volume Information',
  name: 'System Volume Information',
  entryType: 'directory' as const,
  size: undefined,
  ext: undefined,
  hidden: true,
  system: true,
  evidenceRef: fileReference('source', 'hidden-1', 'case-1'),
};

const hiddenDeletedFile = {
  ...videoFile,
  id: 'hidden-deleted-1',
  path: '/evidence/.old.txt',
  name: '.old.txt',
  ext: 'txt',
  deleted: true,
  hidden: true,
  evidenceRef: fileReference('source', 'hidden-deleted-1', 'case-1'),
};

const videoHandle = create(FileHandleSchema, {
  handleId: 'file:video-1',
  size: videoFile.size,
  mime: 'video/mp4',
  previewKind: FilePreviewKind.VIDEO,
  binding: create(EvidenceBindingSchema, {
    capture: {
      source: { caseId: 'case-1', sourceId: 'source', revision: 1n },
      acquisitionId: 'capture-source',
    },
    scopeFingerprint: new Uint8Array(32).fill(1),
    generationIdentity: 'catalog',
    dependencies: [{ caseId: 'case-1', sourceId: 'source', revision: 1n }],
  }),
});

function renderPage() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  const sources: DataSourceSummary[] = mocks.dataSources().data;
  queryClient.setQueryData<CapabilityMatrix>(
    [...CAPABILITY_MATRIX_QUERY_KEY, 'case-1'],
    create(CapabilityMatrixSchema, {
      sources: sources.map((source) => ({
        dataSourceId: source.id,
        capability: CapabilityKind.CATALOG,
        state: CapabilityState.READY,
        revision: 1n,
        derived: false,
        updatedAt: source.importedAt,
      })),
    }),
  );
  return render(
    <QueryClientProvider client={queryClient}>
      <FileBrowser />
    </QueryClientProvider>,
  );
}

describe('FileBrowser media preview', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // The expansion store is shared by every remount of the page, so each test starts
    // from a collapsed tree unless it exercises persistence explicitly.
    resetFileTreeExpansion();
    useFileNavigationStore.getState().cancel();
    mocks.selectionState.setSelectedDirectoryId.mockImplementation((id?: string) => {
      mocks.selectionState.selectedDirectoryId = id;
    });
    mocks.selectionState.selectFile.mockImplementation(
      (reference?: { id: string; evidenceRef: ReturnType<typeof fileReference> }) => {
        Object.assign(mocks.selectionState, { selectedFileId: reference?.id, selectedFileReference: reference });
      },
    );
    Object.assign(mocks.selectionState, {
      selectedDirectoryId: undefined,
      selectedFileId: videoFile.id,
      selectedFileReference: { id: videoFile.id, evidenceRef: videoFile.evidenceRef },
      selectedDirectoryReference: undefined,
      selectedSearchHitId: undefined,
      selectedTimelineId: undefined,
      selectedArtifactFamily: 'LNK',
      selectedArtifactId: undefined,
    });
    Object.assign(mocks.uiState, {
      viewerTab: 'preview',
      fileSortKey: 'name',
      fileSortDirection: 'asc',
    });

    mocks.currentCase.mockReturnValue(queryState({ id: 'case-1', name: 'Case 1' }));
    mocks.dataSources.mockReturnValue(queryState([]));
    mocks.fileTree.mockReturnValue(queryState(rootTree));
    mocks.fileRows.mockReturnValue(
      queryState({
        rows: [videoFile],
        totalCount: 1,
        offset: 0,
        limit: 500,
        truncated: false,
      }),
    );
    mocks.fileChildren.mockReturnValue(
      queryState({
        children: [],
        totalCount: 0,
        offset: 0,
        limit: 500,
        truncated: false,
      }),
    );
    mocks.fileJumpContext.mockReturnValue(queryState(null));
    mocks.fileHandle.mockReturnValue(queryState(videoHandle));
    mocks.fileViewer.mockReturnValue({
      ...queryState({
        handle: videoHandle,
        mode: 'chunked',
        chunkSize: 64 * 1024,
        fileSize: videoHandle.size,
        lines: [],
        rawBytes: new Uint8Array(),
        baseOffset: 0n,
        loadedRanges: [],
        activeOffset: 0n,
        jumpOffsetInput: '0x0',
        isFullyLoaded: false,
        isLoadingMore: false,
        hasMoreBefore: false,
        hasMoreAfter: true,
      }),
      setJumpOffsetInput: vi.fn(),
      jumpToOffset: vi.fn(),
      loadNextRange: vi.fn(),
      loadPreviousRange: vi.fn(),
    });
    mocks.textPreview.mockReturnValue(queryState(null));
    mocks.imagePreview.mockReturnValue(queryState(null));
    mocks.mediaUrl.mockReturnValue(queryState(null));
    mocks.documentPreview.mockReturnValue(queryState(null));
    mocks.ntfsTechnical.mockReturnValue({
      eligible: false,
      technical: undefined,
      loading: false,
      errorText: undefined,
      unsupported: false,
      runs: { rows: [], total: 0 },
      retry: vi.fn(),
    });
  });

  it('passes the case and global MFT identifier through the NTFS model to the inspector', () => {
    const fileId = 'ds:sample-source:mft:0:42';
    const evidenceRef = fileReference('sample-source', 'mft:0:42', 'case-1');
    Object.assign(mocks.selectionState, {
      selectedFileId: fileId,
      selectedFileReference: { id: fileId, evidenceRef },
    });
    mocks.fileRows.mockReturnValue(
      queryState({
        rows: [{ ...videoFile, id: fileId, evidenceRef }],
        totalCount: 1,
        offset: 0,
        limit: 500,
        truncated: false,
      }),
    );
    mocks.ntfsTechnical.mockReturnValue({
      eligible: true,
      loading: true,
      runs: { rows: [], total: 0 },
      retry: vi.fn(),
    });
    const view = renderPage();
    expect(mocks.ntfsTechnical).toHaveBeenCalledWith('case-1', fileId, true, evidenceRef);
    expect(screen.getByText('正在读取 NTFS 技术结构…')).toBeInTheDocument();
    const retry = vi.fn();
    mocks.ntfsTechnical.mockReturnValue({
      eligible: true,
      loading: false,
      errorText: 'NTFS读取失败',
      runs: { rows: [], total: 0 },
      retry,
    });
    view.rerender(
      <QueryClientProvider client={new QueryClient()}>
        <FileBrowser />
      </QueryClientProvider>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('NTFS读取失败');
    fireEvent.click(screen.getByRole('button', { name: '重试读取' }));
    expect(retry).toHaveBeenCalledTimes(1);
  });

  it('enables only the hex preview chain on the hex tab', () => {
    Object.assign(mocks.uiState, {
      viewerTab: 'hex',
    });

    renderPage();

    expect(mocks.fileViewer).toHaveBeenCalledWith(videoFile.evidenceRef, true, 'case-1');
    expect(mocks.textPreview).toHaveBeenCalledWith(videoHandle.handleId, false, 'case-1', videoFile.evidenceRef);
    expect(mocks.imagePreview).toHaveBeenCalledWith(videoHandle.handleId, false, 'case-1', videoFile.evidenceRef);
    expect(mocks.mediaUrl).toHaveBeenCalledWith(videoHandle.handleId, false, 'case-1', videoFile.evidenceRef);
    expect(mocks.fileHandle).toHaveBeenCalledWith(videoFile.evidenceRef, false, 'case-1');
  });

  it('enables only the text preview chain on the text tab', () => {
    Object.assign(mocks.uiState, {
      viewerTab: 'text',
    });

    renderPage();

    expect(mocks.fileViewer).toHaveBeenCalledWith(videoFile.evidenceRef, false, 'case-1');
    expect(mocks.textPreview).toHaveBeenCalledWith(videoHandle.handleId, true, 'case-1', videoFile.evidenceRef);
    expect(mocks.imagePreview).toHaveBeenCalledWith(videoHandle.handleId, false, 'case-1', videoFile.evidenceRef);
    expect(mocks.mediaUrl).toHaveBeenCalledWith(videoHandle.handleId, false, 'case-1', videoFile.evidenceRef);
    expect(mocks.fileHandle).toHaveBeenCalledWith(videoFile.evidenceRef, true, 'case-1');
  });

  it('enables only the matching media preview chain on the preview tab', () => {
    renderPage();

    expect(mocks.fileViewer).toHaveBeenCalledWith(videoFile.evidenceRef, false, 'case-1');
    expect(mocks.textPreview).toHaveBeenCalledWith(videoHandle.handleId, false, 'case-1', videoFile.evidenceRef);
    expect(mocks.imagePreview).toHaveBeenCalledWith(videoHandle.handleId, false, 'case-1', videoFile.evidenceRef);
    expect(mocks.mediaUrl).toHaveBeenCalledWith(videoHandle.handleId, true, 'case-1', videoFile.evidenceRef);
    expect(mocks.fileHandle).toHaveBeenCalledWith(videoFile.evidenceRef, true, 'case-1');
  });

  it('shows large media protocol preparation and keeps extract available', () => {
    mocks.mediaUrl.mockReturnValue(
      queryState({
        handleId: 'file:video-1',
        mimeType: 'video/mp4',
        size: 8_000_000n,
        url: '',
        canReadRanges: true,
        previewMode: 'protocol',
        previewBytes: 0,
      }),
    );

    renderPage();

    expect(screen.getByText(/total=7\.6 MB \/ source=opaque handle/)).toBeDefined();
    fireEvent.click(screen.getByRole('button', { name: '\u63d0\u53d6\u6587\u4ef6' }));
    expect(mocks.extractOpenForFile).toHaveBeenCalledWith(videoFile);
  });

  it('renders small media preview through its session URL', () => {
    mocks.mediaUrl.mockReturnValue(
      queryState({
        url: 'evidence-media://handle/small-media-session',
        handleId: 'file:video-1',
        mimeType: 'video/mp4',
        size: 1024n,
        canReadRanges: true,
        previewMode: 'protocol',
      }),
    );

    renderPage();

    expect(screen.getByTestId('video-viewer').textContent).toContain('evidence-media://handle/small-media-session');
  });

  it('does not crash when selected media has no URL yet', () => {
    mocks.mediaUrl.mockReturnValue(queryState(null));

    renderPage();

    expect(screen.getByText('\u52a0\u8f7d\u89c6\u9891\u9884\u89c8...')).toBeDefined();
  });

  it('renders protocol media preview with scoped evidence URL', () => {
    mocks.mediaUrl.mockReturnValue(
      queryState({
        url: 'evidence-media://handle/ZmlsZTp2aWRlby0x',
        handleId: 'file:video-1',
        mimeType: 'video/mp4',
        size: 8_000_000n,
        canReadRanges: true,
        previewMode: 'protocol',
      }),
    );

    renderPage();

    expect(screen.getByTestId('video-viewer').textContent).toContain('evidence-media://handle/ZmlsZTp2aWRlby0x');
    expect(screen.getByTestId('video-viewer').textContent).not.toContain('C:\\');
    expect(screen.getByTestId('video-viewer').textContent).not.toContain('D:\\');
  });

  it('does not render paging controls in hex preview mode', () => {
    Object.assign(mocks.uiState, {
      viewerTab: 'hex',
    });
    mocks.fileViewer.mockReturnValue({
      ...queryState({
        handle: create(FileHandleSchema, { ...videoHandle, handleId: 'file:hex-1', size: 2048n, mime: 'image/png' }),
        mode: 'full',
        chunkSize: 64 * 1024,
        fileSize: 2048n,
        lines: [
          '00000000  89 50 4E 47 0D 0A 1A 0A  00 00 00 0D 49 48 44 52',
          '00000010  00 00 07 80 00 04 38 08  06 00 00 00 E8 D3 C1',
        ],
        rawBytes: new Uint8Array([0x89, 0x50, 0x4e, 0x47]),
        baseOffset: 0n,
        loadedRanges: [{ start: 0n, end: 2048n }],
        activeOffset: 0n,
        jumpOffsetInput: '0x0',
        isFullyLoaded: true,
        isLoadingMore: false,
        hasMoreBefore: false,
        hasMoreAfter: false,
      }),
      setJumpOffsetInput: vi.fn(),
      jumpToOffset: vi.fn(),
      loadNextRange: vi.fn(),
      loadPreviousRange: vi.fn(),
    });

    renderPage();

    expect(screen.queryByText('上一页')).toBeNull();
    expect(screen.queryByText('下一页')).toBeNull();
    expect(screen.queryByText(/显示第/)).toBeNull();
    expect(screen.getByText('完整 Hex 预览')).toBeDefined();
    expect(screen.queryByRole('button', { name: '跳转' })).toBeNull();
  });

  it('shows hidden and system files by default and reloads rows when disabled', async () => {
    const visibleRows = [videoFile, deletedFile];
    const allRows = [videoFile, deletedFile, hiddenFile];
    mocks.fileRows.mockImplementation((_parentId, _offset, _limit, showHidden) =>
      queryState({
        rows: showHidden ? allRows : visibleRows,
        totalCount: showHidden ? allRows.length : visibleRows.length,
        offset: 0,
        limit: 500,
        truncated: false,
      }),
    );

    renderPage();

    expect(mocks.fileTree).toHaveBeenCalledWith(true, 'case-1');
    expect(mocks.fileRows).toHaveBeenCalledWith('root', 0, 500, true, 'name', 'asc', 'case-1');
    expect(screen.getByText('System Volume Information')).toBeDefined();

    fireEvent.click(screen.getByTestId('file-visibility-toggle'));

    await waitFor(() => expect(mocks.fileTree).toHaveBeenLastCalledWith(false, 'case-1'));
    await waitFor(() =>
      expect(mocks.fileRows).toHaveBeenLastCalledWith('root', 0, 500, false, 'name', 'asc', 'case-1'),
    );
    expect(screen.queryByText('System Volume Information')).toBeNull();
  });

  it('loads more tree children so hidden system directories remain reachable in large roots', async () => {
    Object.assign(mocks.selectionState, {
      selectedDirectoryId: undefined,
      selectedFileId: undefined,
    });
    const firstChildren = Array.from({ length: 500 }, (_, index) => ({
      id: `dir-${index}`,
      name: `Dir ${index}`,
      depth: 1,
      hasChildren: false,
      hidden: false,
      system: false,
      deleted: false,
    }));
    const nextChildren = [
      {
        id: 'svi',
        name: 'System Volume Information',
        depth: 1,
        hasChildren: true,
        hidden: true,
        system: true,
        deleted: false,
      },
    ];

    mocks.fileChildren.mockImplementation((parentId, offset, limit, showHidden) => {
      if (!showHidden) {
        return queryState({
          children: [],
          totalCount: 0,
          offset,
          limit,
          truncated: false,
        });
      }
      return queryState({
        children: offset === 0 ? firstChildren : nextChildren,
        totalCount: 501,
        offset,
        limit,
        truncated: offset === 0,
      });
    });
    mocks.fileRows.mockReturnValue(
      queryState({
        rows: [videoFile],
        totalCount: 1,
        offset: 0,
        limit: 500,
        truncated: false,
      }),
    );

    renderPage();

    await waitFor(() => expect(mocks.fileChildren).toHaveBeenCalledWith('root', 0, 500, true, 'case-1'));
    expect(screen.queryByText('System Volume Information')).toBeNull();

    fireEvent.click(screen.getByTestId('load-more-tree-children'));

    await waitFor(() => expect(mocks.fileChildren).toHaveBeenLastCalledWith('root', 500, 500, true, 'case-1'));
    const treeViewport = document.querySelector('[data-radix-scroll-area-viewport]') as HTMLElement;
    treeViewport.scrollTop = 501 * 28;
    fireEvent.scroll(treeViewport);
    await waitFor(() => expect(screen.getByText('System Volume Information')).toBeDefined());
  });

  it('renders deleted and hidden states as icon overlays', () => {
    Object.assign(mocks.selectionState, {
      selectedFileId: undefined,
    });
    mocks.fileRows.mockReturnValue(
      queryState({
        rows: [deletedFile, hiddenFile, hiddenDeletedFile],
        totalCount: 3,
        offset: 0,
        limit: 500,
        truncated: false,
      }),
    );

    renderPage();

    const deletedRow = screen.getByText('old.docx').closest('tr');
    const hiddenRow = screen.getByText('System Volume Information').closest('tr');
    const bothRow = screen.getByText('.old.txt').closest('tr');

    expect(deletedRow?.querySelector('[data-deleted="true"]')).toBeTruthy();
    expect(deletedRow?.querySelector('[data-hidden="true"]')).toBeNull();
    expect(hiddenRow?.querySelector('[data-hidden="true"]')).toBeTruthy();
    expect(hiddenRow?.querySelector('[data-deleted="true"]')).toBeNull();
    expect(bothRow?.querySelector('[data-deleted="true"]')).toBeTruthy();
    expect(bothRow?.querySelector('[data-hidden="true"]')).toBeTruthy();
  });

  it('wraps partition roots under data source parent nodes when data sources exist', async () => {
    mocks.fileTree.mockReturnValue(
      queryState([
        {
          id: 'root-ds-1',
          name: 'Partition 1 (NTFS)',
          depth: 0,
          hasChildren: true,
          dataSourceId: 'ds-1',
          expanded: true,
          hidden: false,
          system: false,
          deleted: false,
        },
      ]),
    );
    mocks.dataSources.mockReturnValue(
      queryState([
        {
          id: 'ds-1',
          name: 'Demo Source',
          kind: 'e01',
          sourcePath: 'E:/demo.E01',
          importedAt: '2026-06-01T10:00:00Z',
          platform: 'windows',
          partitions: [
            {
              index: 1,
              name: 'Basic data partition',
              kindLabel: 'Basic data',
              status: 'supported',
              offset: 0,
              length: 1024,
              filesystem: 'NTFS',
            },
          ],
        },
      ]),
    );

    renderPage();

    // Data source nodes are rendered at the top of the file tree
    const dsElements = await screen.findAllByText(/Demo Source/);
    expect(dsElements.length).toBeGreaterThan(0);
    // The raw partition root name is never shown \u2014 only the formatted version
    expect(screen.queryByText('Partition 1 (NTFS)')).toBeNull();
  });

  it('keeps roots isolated per data source and does not fetch rows for synthetic nodes', async () => {
    Object.assign(mocks.selectionState, {
      selectedDirectoryId: undefined,
      selectedFileId: undefined,
    });
    mocks.fileTree.mockReturnValue(
      queryState([
        {
          id: 'root-ds-1',
          name: 'Partition 1 (NTFS)',
          depth: 0,
          hasChildren: true,
          dataSourceId: 'ds-1',
          expanded: false,
          hidden: false,
          system: false,
          deleted: false,
        },
        {
          id: 'root-ds-2',
          name: 'Partition 2 (FAT)',
          depth: 0,
          hasChildren: true,
          dataSourceId: 'ds-2',
          expanded: false,
          hidden: false,
          system: false,
          deleted: false,
        },
      ]),
    );
    mocks.dataSources.mockReturnValue(
      queryState([
        {
          id: 'ds-1',
          name: 'Windows Source',
          kind: 'e01',
          sourcePath: 'E:/windows.E01',
          importedAt: '2026-06-01T10:00:00Z',
          platform: 'windows',
          partitions: [
            {
              index: 1,
              name: 'Windows',
              kindLabel: 'NTFS',
              status: 'supported',
              offset: 0,
              length: 1024,
              filesystem: 'NTFS',
            },
          ],
        },
        {
          id: 'ds-2',
          name: 'Linux Source',
          kind: 'raw',
          sourcePath: 'E:/linux.raw',
          importedAt: '2026-06-02T10:00:00Z',
          platform: 'linux',
          partitions: [
            {
              index: 2,
              name: 'Linux',
              kindLabel: 'FAT',
              status: 'supported',
              offset: 1024,
              length: 2048,
              filesystem: 'FAT',
            },
          ],
        },
      ]),
    );

    renderPage();

    // FileTreeDataSourceNode rows are the only elements with role="button" whose
    // accessible name includes the data source name — this disambiguates them from
    // the breadcrumb and inspector panel, which also render the same source name.
    const windowsTreeNode = await screen.findByRole('button', { name: /Windows Source/ });
    const linuxTreeNode = screen.getByRole('button', { name: /Linux Source/ });
    expect(windowsTreeNode).toBeDefined();
    expect(linuxTreeNode).toBeDefined();

    // ds-1 (Windows Source) auto-expands first; only its own root should show.
    await waitFor(() => expect(screen.getByText('分区1（NTFS）')).toBeDefined());
    expect(screen.queryByText('分区2（FAT）')).toBeNull();
    expect(mocks.fileRows).toHaveBeenCalledWith(undefined, 0, 500, true, 'name', 'asc', 'case-1');

    fireEvent.click(windowsTreeNode); // collapse ds-1
    fireEvent.click(linuxTreeNode); // expand ds-2
    await waitFor(() => expect(screen.getByText('分区2（FAT）')).toBeDefined());
    expect(screen.queryByText('分区1（NTFS）')).toBeNull();
  });

  it('formats partition roots with their own data source metadata when sources share partition indexes', async () => {
    Object.assign(mocks.selectionState, {
      selectedDirectoryId: undefined,
      selectedFileId: undefined,
    });
    mocks.fileTree.mockReturnValue(
      queryState([
        {
          id: 'root-ds-win-p1',
          name: 'Partition 1 (NTFS)',
          depth: 0,
          hasChildren: true,
          dataSourceId: 'ds-win',
          expanded: false,
          hidden: false,
          system: false,
          deleted: false,
        },
        {
          id: 'root-ds-linux-p1',
          name: 'Partition 1 (XFS)',
          depth: 0,
          hasChildren: true,
          dataSourceId: 'ds-linux',
          expanded: false,
          hidden: false,
          system: false,
          deleted: false,
        },
      ]),
    );
    mocks.dataSources.mockReturnValue(
      queryState([
        {
          id: 'ds-win',
          name: 'Windows Source',
          kind: 'e01',
          sourcePath: 'D:/evidence/windows.E01',
          importedAt: '2026-06-01T10:00:00Z',
          platform: 'windows',
          partitions: [
            {
              index: 1,
              name: 'Basic data partition',
              kindLabel: 'Basic data',
              status: 'supported',
              offset: 0,
              length: 1024,
              filesystem: 'NTFS',
            },
          ],
        },
        {
          id: 'ds-linux',
          name: 'Linux Source',
          kind: 'e01',
          sourcePath: 'D:/evidence/linux.E01',
          importedAt: '2026-06-02T10:00:00Z',
          platform: 'linux',
          partitions: [
            {
              index: 1,
              name: 'Linux root LV',
              kindLabel: 'Linux LVM',
              status: 'supported',
              offset: 2048,
              length: 4096,
              filesystem: 'XFS',
            },
          ],
        },
      ]),
    );

    renderPage();

    const windowsTreeNode = await screen.findByRole('button', { name: /Windows Source/ });
    const linuxTreeNode = screen.getByRole('button', { name: /Linux Source/ });

    await waitFor(() => expect(screen.getByText('分区1（NTFS）')).toBeDefined());
    expect(screen.queryByText('分区1（XFS）')).toBeNull();

    fireEvent.click(windowsTreeNode);
    fireEvent.click(linuxTreeNode);

    await waitFor(() => expect(screen.getByText('分区1（XFS）')).toBeDefined());
    expect(screen.queryByText('分区1（NTFS）')).toBeNull();
  });

  it('uses jump context to reveal off-page selected files and enable hidden visibility when needed', async () => {
    const target = catalogRow(
      create(FileEntryRowSchema, {
        id: 'hidden-offpage',
        parentId: 'dir-hidden',
        path: '/evidence/secret.dat',
        name: 'secret.dat',
        entryType: 'file',
        hidden: true,
        evidenceRef: fileReference('source', 'hidden-offpage', 'case-1'),
      }),
    );
    const directory = catalogRow(
      create(FileEntryRowSchema, {
        id: 'dir-hidden',
        parentId: 'root',
        path: '/evidence/hidden',
        name: 'hidden',
        entryType: 'directory',
        hidden: true,
        evidenceRef: fileReference('source', 'dir-hidden', 'case-1'),
      }),
    );
    Object.assign(mocks.selectionState, {
      selectedDirectoryId: 'root',
      selectedFileId: 'hidden-offpage',
      selectedFileReference: { id: target.id, evidenceRef: target.evidenceRef },
    });
    mocks.fileRows.mockImplementation((parentId, offset, _limit, showHidden) =>
      queryState({
        rows: parentId === 'dir-hidden' && offset === 500 && showHidden ? [target] : [],
        totalCount: parentId === 'dir-hidden' && showHidden ? 501 : 0,
        offset,
        limit: 500,
        truncated: false,
      }),
    );
    mocks.fileJumpContext.mockImplementation((fileId, showHidden) =>
      queryState(
        fileId
          ? catalogJump(
              create(FileJumpContextSchema, {
                target,
                directory,
                ancestorDirectoryIds: ['root', 'dir-hidden'],
                ancestorNodes: rootTree,
                ancestorsComplete: true,
                rowOffset: 500n,
                requiresShowHidden: !showHidden,
              }),
            )
          : null,
      ),
    );

    renderPage();

    await waitFor(() =>
      expect(mocks.fileJumpContext).toHaveBeenCalledWith(target.evidenceRef, true, 500, 'name', 'asc', 'case-1'),
    );
    await waitFor(() => expect(mocks.fileTree).toHaveBeenLastCalledWith(true, 'case-1'));
    await waitFor(() => expect(mocks.selectionState.selectedDirectoryId).toBe('dir-hidden'));
    await waitFor(() =>
      expect(mocks.fileRows).toHaveBeenLastCalledWith('dir-hidden', 500, 500, true, 'name', 'asc', 'case-1'),
    );
    expect(screen.getAllByText('secret.dat').length).toBeGreaterThan(0);
  });

  it('reveals the jumped directory inside the tree instead of only the file list', async () => {
    const evidenceRef = fileReference('source', 'deep-file', 'case-1');
    Object.assign(mocks.selectionState, {
      selectedDirectoryId: 'root',
      selectedFileId: 'deep-file',
      selectedFileReference: { id: 'deep-file', evidenceRef },
    });
    mocks.dataSources.mockReturnValue(queryState([]));
    mocks.fileTree.mockReturnValue(queryState(rootTree));
    mocks.fileChildren.mockImplementation((parentId, offset, limit) => {
      const children =
        parentId === 'root'
          ? [
              {
                id: 'dir-mid',
                evidenceRef: fileReference('source', 'dir-mid', 'case-1'),
                name: 'mid-branch',
                depth: 1,
                hasChildren: true,
                deleted: false,
                hidden: false,
                system: false,
              },
            ]
          : parentId === 'dir-mid'
            ? [
                {
                  id: 'dir-deep',
                  evidenceRef: fileReference('source', 'dir-deep', 'case-1'),
                  name: 'deep-branch',
                  depth: 2,
                  hasChildren: true,
                  deleted: false,
                  hidden: false,
                  system: false,
                },
              ]
            : [];
      return queryState({ children, totalCount: children.length, offset, limit, truncated: false });
    });
    const deepFile = {
      ...videoFile,
      id: 'deep-file',
      parentId: 'dir-deep',
      path: '/evidence/deep/secret.dat',
      name: 'secret.dat',
      ext: 'dat',
      evidenceRef,
    };
    mocks.fileRows.mockImplementation((parentId) =>
      queryState({
        rows: parentId === 'dir-deep' ? [deepFile] : [],
        totalCount: parentId === 'dir-deep' ? 1 : 0,
        offset: 0,
        limit: 500,
        truncated: false,
      }),
    );
    mocks.fileJumpContext.mockReturnValue(
      queryState(
        catalogJump(
          create(FileJumpContextSchema, {
            target: deepFile,
            directory: {
              ...deepFile,
              id: 'dir-deep',
              name: 'deep-branch',
              entryType: 'directory',
              evidenceRef: fileReference('source', 'dir-deep', 'case-1'),
            },
            ancestorDirectoryIds: ['root', 'dir-mid'],
            ancestorNodes: [
              rootTree[0],
              create(FileTreeNodeSchema, {
                id: 'dir-mid',
                name: 'mid-branch',
                depth: 1,
                hasChildren: true,
                evidenceRef: fileReference('source', 'dir-mid', 'case-1'),
              }),
            ],
            ancestorsComplete: true,
            rowOffset: 0n,
            requiresShowHidden: false,
          }),
        ),
      ),
    );

    renderPage();

    await waitFor(() => expect(screen.getAllByText('deep-branch').length).toBeGreaterThan(0));
    await waitFor(() => expect(mocks.selectionState.selectedDirectoryId).toBe('dir-deep'));
    expect(mocks.selectionState.setSelectedDirectoryId).not.toHaveBeenCalledWith('root');
    expect(screen.getAllByText('secret.dat').length).toBeGreaterThan(0);
  });

  it('restores the expanded tree path after leaving and re-entering the page', async () => {
    const evidenceRef = fileReference('source', 'deep-file', 'case-1');
    Object.assign(mocks.selectionState, {
      selectedDirectoryId: 'root',
      selectedFileId: 'deep-file',
      selectedFileReference: { id: 'deep-file', evidenceRef },
    });
    mocks.dataSources.mockReturnValue(queryState([]));
    mocks.fileTree.mockReturnValue(queryState(rootTree));
    mocks.fileChildren.mockImplementation((parentId, offset, limit) => {
      const children =
        parentId === 'root'
          ? [
              {
                id: 'dir-mid',
                evidenceRef: fileReference('source', 'dir-mid', 'case-1'),
                name: 'mid-branch',
                depth: 1,
                hasChildren: true,
                deleted: false,
                hidden: false,
                system: false,
              },
            ]
          : parentId === 'dir-mid'
            ? [
                {
                  id: 'dir-deep',
                  evidenceRef: fileReference('source', 'dir-deep', 'case-1'),
                  name: 'deep-branch',
                  depth: 2,
                  hasChildren: true,
                  deleted: false,
                  hidden: false,
                  system: false,
                },
              ]
            : [];
      return queryState({ children, totalCount: children.length, offset, limit, truncated: false });
    });
    const deepFile = {
      ...videoFile,
      id: 'deep-file',
      parentId: 'dir-deep',
      path: '/evidence/deep/secret.dat',
      name: 'secret.dat',
      ext: 'dat',
      evidenceRef,
    };
    mocks.fileRows.mockImplementation((parentId) =>
      queryState({
        rows: parentId === 'dir-deep' ? [deepFile] : [],
        totalCount: parentId === 'dir-deep' ? 1 : 0,
        offset: 0,
        limit: 500,
        truncated: false,
      }),
    );
    mocks.fileJumpContext.mockReturnValue(
      queryState(
        catalogJump(
          create(FileJumpContextSchema, {
            target: deepFile,
            directory: {
              ...deepFile,
              id: 'dir-deep',
              name: 'deep-branch',
              entryType: 'directory',
              evidenceRef: fileReference('source', 'dir-deep', 'case-1'),
            },
            ancestorDirectoryIds: ['root', 'dir-mid'],
            ancestorNodes: [
              rootTree[0],
              create(FileTreeNodeSchema, {
                id: 'dir-mid',
                name: 'mid-branch',
                depth: 1,
                hasChildren: true,
                evidenceRef: fileReference('source', 'dir-mid', 'case-1'),
              }),
            ],
            ancestorsComplete: true,
            rowOffset: 0n,
            requiresShowHidden: false,
          }),
        ),
      ),
    );

    const first = renderPage();
    await waitFor(() => expect(screen.getAllByText('deep-branch').length).toBeGreaterThan(0));
    await waitFor(() => expect(mocks.selectionState.selectedDirectoryId).toBe('dir-deep'));
    first.unmount();

    // Re-entering the page no longer has the jump context (it was a one-shot lookup) and
    // a fresh query cache: only the remembered expansion can rebuild the visible path.
    mocks.fileJumpContext.mockReturnValue(queryState(null));
    mocks.selectionState.setSelectedDirectoryId.mockClear();

    renderPage();

    await waitFor(() => expect(screen.getAllByText('deep-branch').length).toBeGreaterThan(0));
    expect(mocks.selectionState.setSelectedDirectoryId).not.toHaveBeenCalledWith('root');
  });

  it('renders the file tree when a case is active', async () => {
    renderPage();
    // The root node appears in both the tree and the breadcrumb, so assert presence
    // rather than a single match.
    expect((await screen.findAllByText('Root')).length).toBeGreaterThan(0);
  });
});
