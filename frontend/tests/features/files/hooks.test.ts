import { createElement, StrictMode } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, render, renderHook, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { HexViewer } from '@/components/viewers/HexViewer';
import type { FileChildrenPage, MediaUrl, ViewerRangeResponse } from '@/types/models';
import { create } from '@bufbuild/protobuf';
import { FileRangeSchema } from '@/gen/proto/meow/viewer/v1/viewer_pb';
import { SourceRevisionRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';
import { EvidenceBindingSchema } from '@/gen/proto/meow/evidence/v1/binding_pb';
import { fileReferenceMessage } from '../../support/file-reference-message';

const viewerSource = create(SourceRevisionRefSchema, {
  caseId: 'viewer-case',
  sourceId: 'viewer-source',
  revision: 1n,
});
const viewerBinding = create(EvidenceBindingSchema, {
  capture: { source: viewerSource, acquisitionId: 'viewer-capture' },
  scopeFingerprint: new Uint8Array(32),
  generationIdentity: 'viewer-generation',
  dependencies: [viewerSource],
});

const mocks = vi.hoisted(() => ({
  getFileTree: vi.fn(),
  getFileChildrenPage: vi.fn(),
  getMediaUrl: vi.fn(),
  openFileHandle: vi.fn(),
  closeFileHandle: vi.fn(),
  readFileRange: vi.fn(),
  getTextPreview: vi.fn(),
  getImagePreview: vi.fn(),
  importDataSource: vi.fn(),
}));

vi.mock('@/lib/api/files', () => ({
  getFileTree: mocks.getFileTree,
  getMediaUrl: mocks.getMediaUrl,
  getFileRows: vi.fn(),
  getFileRowsPage: vi.fn(),
  getFileJumpContext: vi.fn(),
  getFileChildren: vi.fn(),
  getFileChildrenPage: mocks.getFileChildrenPage,
  openFileHandle: mocks.openFileHandle,
  closeFileHandle: mocks.closeFileHandle,
  readFileRange: mocks.readFileRange,
  extractFile: vi.fn(),
  getTextPreview: mocks.getTextPreview,
  getImagePreview: mocks.getImagePreview,
}));

vi.mock('@/lib/api/imports', () => ({
  importDataSource: mocks.importDataSource,
}));

vi.mock('@/features/jobs/hooks', () => ({
  expectJobsSnapshotActivity: vi.fn(),
}));

vi.mock('@/lib/query/cache-invalidation', () => ({
  invalidateImportProjectionQueries: vi.fn(),
}));

import {
  useFileHandle,
  useFileChildrenPage,
  useFileTree,
  useFileViewer,
  useImagePreview,
  useMediaUrl,
  useTextPreview,
} from '@/features/files/hooks';
import { useImportDataSource } from '@/features/import/hooks/use-import-data-source';

function createWrapper(
  queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  }),
) {
  return function Wrapper({ children }: { children: React.ReactNode }) {
    return createElement(QueryClientProvider, { client: queryClient }, children);
  };
}

function createStrictWrapper() {
  const Wrapper = createWrapper();
  return function StrictWrapper({ children }: { children: React.ReactNode }) {
    return createElement(StrictMode, null, createElement(Wrapper, null, children));
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

describe('files hooks', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mocks.closeFileHandle.mockResolvedValue(false);
  });

  describe('useFileTree', () => {
    it('fetches file tree with showHidden=false by default', async () => {
      const fakeTree = [{ id: 'root', name: 'Partition 0', isDirectory: true, children: [] }];
      mocks.getFileTree.mockResolvedValue(fakeTree);

      const { result } = renderHook(() => useFileTree(undefined, 'case-a'), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(result.current.data).toEqual(fakeTree);
      expect(mocks.getFileTree).toHaveBeenCalledWith('case-a', false);
    });

    it('passes showHidden=true when set', async () => {
      mocks.getFileTree.mockResolvedValue([]);

      const { result } = renderHook(() => useFileTree(true, 'case-a'), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(mocks.getFileTree).toHaveBeenCalledWith('case-a', true);
    });

    it('keeps a freshly loaded tree within its stale time', async () => {
      mocks.getFileTree.mockResolvedValue([]);

      const { result } = renderHook(() => useFileTree(undefined, 'case-a'), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(result.current.isStale).toBe(false);
    });

    it('does not reuse a parent page after its catalog generation changes', async () => {
      const firstPage = deferred<FileChildrenPage>();
      const secondPage = deferred<FileChildrenPage>();
      mocks.getFileChildrenPage.mockReturnValueOnce(firstPage.promise).mockReturnValueOnce(secondPage.promise);

      const { result, rerender } = renderHook(
        ({ generation }) =>
          useFileChildrenPage(fileReferenceMessage('same-parent', 'case-a', 'source-a', 1n, generation)),
        {
          initialProps: { generation: 'catalog-1' },
          wrapper: createWrapper(),
        },
      );

      await waitFor(() =>
        expect(mocks.getFileChildrenPage).toHaveBeenCalledWith(fileReferenceMessage('same-parent'), 0, 500, false),
      );
      await act(async () => {
        firstPage.resolve({
          children: [
            { id: 'child-a', name: 'A', depth: 1, hasChildren: false, deleted: false, hidden: false, system: false },
          ],
          totalCount: 1,
          offset: 0,
          limit: 500,
          truncated: false,
        });
        await firstPage.promise;
      });
      await waitFor(() => expect(result.current.data?.children[0]?.id).toBe('child-a'));

      rerender({ generation: 'catalog-2' });

      expect(result.current.data).toBeUndefined();
    });
  });

  describe('useImportDataSource', () => {
    it('binds the typed import request to the current case', async () => {
      mocks.importDataSource.mockResolvedValue({
        caseId: 'case-import',
        runId: 'run-import-1',
        attemptId: 'attempt-import-1',
        state: 'queued',
      });
      const queryClient = new QueryClient({
        defaultOptions: {
          queries: { retry: false, staleTime: Infinity },
          mutations: { retry: false },
        },
      });
      queryClient.setQueryData(['case', 'current'], { id: 'case-import', name: 'Import' });
      const request = {
        clientRequestKey: 'import-hook-request',
        sourcePath: 'D:/evidence/linux.E01',
        platform: 'linux' as const,
      };
      const { result } = renderHook(() => useImportDataSource(), {
        wrapper: createWrapper(queryClient),
      });

      await act(async () => {
        await result.current.mutateAsync(request);
      });

      expect(mocks.importDataSource).toHaveBeenCalledWith({ ...request, caseId: 'case-import' });
    });
  });

  describe('useMediaUrl', () => {
    it('is disabled when no session handle is provided', () => {
      const { result } = renderHook(() => useMediaUrl(), {
        wrapper: createWrapper(),
      });

      expect(result.current.fetchStatus).toBe('idle');
      expect(mocks.getMediaUrl).not.toHaveBeenCalled();
    });

    it('returns protocol mode directly without reading range', async () => {
      mocks.getMediaUrl.mockResolvedValue({
        url: 'evidence-media://handle/abc123',
        handleId: 'abc123',
        mimeType: 'video/mp4',
        size: 1024n,
        canReadRanges: true,
      });

      const fileRef = fileReferenceMessage('media-1');
      const { result, unmount } = renderHook(() => useMediaUrl('abc123', true, 'case-a', fileRef), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(result.current.data?.previewMode).toBe('protocol');
      expect(result.current.data?.url).toBe('evidence-media://handle/abc123');
      expect(mocks.getMediaUrl).toHaveBeenCalledWith('abc123');
      expect(mocks.readFileRange).not.toHaveBeenCalled();
      unmount();
      await waitFor(() => expect(mocks.closeFileHandle).toHaveBeenCalledWith('abc123'));
    });

    it('preserves exact media lengths above the JavaScript integer range', async () => {
      const size = 9_007_199_254_740_993n;
      mocks.getMediaUrl.mockResolvedValue({
        url: 'evidence-media://handle/h1',
        handleId: 'h1',
        mimeType: 'audio/mp3',
        size,
        canReadRanges: true,
      });

      const { result } = renderHook(() => useMediaUrl('h1'), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(result.current.data?.previewMode).toBe('protocol');
      expect(result.current.data?.size).toBe(size);
      expect(mocks.readFileRange).not.toHaveBeenCalled();
    });

    it('releases the previous media session when the evidence reference changes', async () => {
      mocks.getMediaUrl.mockResolvedValue({
        url: 'evidence-media://handle/h2',
        handleId: 'h2',
        mimeType: 'video/mp4',
        size: 4n,
        canReadRanges: true,
      });
      mocks.getMediaUrl.mockResolvedValueOnce({
        url: 'evidence-media://handle/h1',
        handleId: 'h1',
        mimeType: 'video/mp4',
        size: 4n,
        canReadRanges: true,
      });
      const { result, rerender, unmount } = renderHook(
        ({ handleId, fileRef }) => useMediaUrl(handleId, true, 'case-a', fileRef),
        {
          initialProps: { handleId: 'h1', fileRef: fileReferenceMessage('media-1') },
          wrapper: createWrapper(),
        },
      );
      await waitFor(() => expect(result.current.data?.handleId).toBe('h1'));
      rerender({ handleId: 'h2', fileRef: fileReferenceMessage('media-2') });
      await waitFor(() => expect(result.current.data?.handleId).toBe('h2'));
      await waitFor(() => expect(mocks.closeFileHandle).toHaveBeenCalledWith('h1'));
      expect(mocks.closeFileHandle).not.toHaveBeenCalledWith('h2');
      expect(mocks.readFileRange).not.toHaveBeenCalled();
      unmount();
      await waitFor(() => expect(mocks.closeFileHandle).toHaveBeenCalledWith('h2'));
    });

    it('preserves an empty media session without fetching evidence ranges', async () => {
      mocks.getMediaUrl.mockResolvedValue({
        url: 'evidence-media://handle/h3',
        handleId: 'h3',
        mimeType: 'video/mp4',
        size: 0n,
        canReadRanges: true,
      });

      const { result } = renderHook(() => useMediaUrl('h3'), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(result.current.data?.previewMode).toBe('protocol');
      expect(result.current.data?.size).toBe(0n);
      expect(mocks.readFileRange).not.toHaveBeenCalled();
    });

    it('closes a media session that resolves after its owner is released', async () => {
      const pending = deferred<MediaUrl>();
      mocks.getMediaUrl.mockReturnValue(pending.promise);
      const { unmount } = renderHook(() => useMediaUrl('h-late'), {
        wrapper: createWrapper(),
      });
      await waitFor(() => expect(mocks.getMediaUrl).toHaveBeenCalledWith('h-late'));
      unmount();
      pending.resolve({
        url: 'evidence-media://handle/h-late',
        handleId: 'h-late',
        mimeType: 'video/mp4',
        size: 4n,
        canReadRanges: true,
      });
      await waitFor(() => expect(mocks.closeFileHandle).toHaveBeenCalledWith('h-late'));
    });

    it('surfaces media session errors without opening another reader', async () => {
      const failure = new Error('media session expired');
      mocks.getMediaUrl.mockRejectedValue(failure);

      const { result } = renderHook(() => useMediaUrl('h-failed'), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isError).toBe(true));
      expect(result.current.error).toBe(failure);
      expect(mocks.openFileHandle).not.toHaveBeenCalled();
      expect(mocks.readFileRange).not.toHaveBeenCalled();
    });
  });

  describe('preview hook gating', () => {
    it('keeps handle and hex range calls idle when disabled', () => {
      const { result: handleResult } = renderHook(() => useFileHandle(fileReferenceMessage('file-disabled'), false), {
        wrapper: createWrapper(),
      });
      const { result: viewerResult } = renderHook(() => useFileViewer(fileReferenceMessage('file-disabled'), false), {
        wrapper: createWrapper(),
      });

      expect(handleResult.current.fetchStatus).toBe('idle');
      expect(viewerResult.current.fetchStatus).toBe('idle');
      expect(mocks.openFileHandle).not.toHaveBeenCalled();
      expect(mocks.readFileRange).not.toHaveBeenCalled();
    });

    it('keeps text, image, and media preview calls idle when disabled', () => {
      const { result: textResult } = renderHook(() => useTextPreview('file-disabled', false), {
        wrapper: createWrapper(),
      });
      const { result: imageResult } = renderHook(() => useImagePreview('file-disabled', false), {
        wrapper: createWrapper(),
      });
      const { result: mediaResult } = renderHook(() => useMediaUrl('file-disabled', false), {
        wrapper: createWrapper(),
      });

      expect(textResult.current.fetchStatus).toBe('idle');
      expect(imageResult.current.fetchStatus).toBe('idle');
      expect(mediaResult.current.fetchStatus).toBe('idle');
      expect(mocks.getTextPreview).not.toHaveBeenCalled();
      expect(mocks.getImagePreview).not.toHaveBeenCalled();
      expect(mocks.getMediaUrl).not.toHaveBeenCalled();
      expect(mocks.readFileRange).not.toHaveBeenCalled();
    });
  });

  describe('useFileViewer', () => {
    it('reuses the active hex session when its tab is hidden and restored', async () => {
      mocks.openFileHandle.mockResolvedValue({
        binding: viewerBinding,
        handleId: 'file:tab-toggle',
        size: 4096n,
        mime: 'application/octet-stream',
      });
      mocks.readFileRange.mockResolvedValue({
        sourceRevision: viewerSource,
        offset: 0n,
        eof: false,
        data: new Uint8Array([0x41]),
      });

      const { result, rerender, unmount } = renderHook(
        ({ enabled }) => useFileViewer(fileReferenceMessage('file-tab-toggle'), enabled),
        {
          initialProps: { enabled: true },
          wrapper: createWrapper(),
        },
      );

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      rerender({ enabled: false });
      rerender({ enabled: true });

      await waitFor(() => expect(result.current.data?.handle.handleId).toBe('file:tab-toggle'));
      expect(mocks.openFileHandle).toHaveBeenCalledTimes(1);
      expect(mocks.readFileRange).toHaveBeenCalledTimes(1);
      expect(mocks.closeFileHandle).not.toHaveBeenCalledWith('file:tab-toggle');

      unmount();
      await waitFor(() => expect(mocks.closeFileHandle).toHaveBeenCalledWith('file:tab-toggle'));
    });

    it('loads small files completely instead of fixed 96 bytes', async () => {
      mocks.openFileHandle.mockResolvedValue({
        binding: viewerBinding,
        handleId: 'file:small',
        size: 4096n,
        mime: 'application/octet-stream',
      });
      mocks.readFileRange.mockResolvedValue({
        sourceRevision: viewerSource,
        offset: 0n,
        eof: true,
        data: Uint8Array.from({ length: 4096 }, (_, index) => index % 256),
      });

      const { result } = renderHook(() => useFileViewer(fileReferenceMessage('file-small')), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(mocks.readFileRange).toHaveBeenCalledWith({
        handleId: 'file:small',
        offset: 0n,
        length: 4096,
      });
      expect(result.current.data?.mode).toBe('full');
      expect(result.current.data?.isFullyLoaded).toBe(true);
    });

    it('loads large files in 64KB chunks and can jump to a later chunk', async () => {
      mocks.openFileHandle.mockResolvedValue({
        binding: viewerBinding,
        handleId: 'file:large',
        size: 3n * 1024n * 1024n,
        mime: 'application/octet-stream',
      });
      mocks.readFileRange
        .mockResolvedValueOnce({
          sourceRevision: viewerSource,
          offset: 0n,
          eof: false,
          data: new Uint8Array([0x41, 0x42, 0x43, 0x44]),
        })
        .mockResolvedValueOnce({
          sourceRevision: viewerSource,
          offset: 64n * 1024n,
          eof: false,
          data: new Uint8Array([0x45, 0x46, 0x47, 0x48]),
        });

      const { result } = renderHook(() => useFileViewer(fileReferenceMessage('file-large')), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(mocks.readFileRange).toHaveBeenNthCalledWith(1, {
        handleId: 'file:large',
        offset: 0n,
        length: 64 * 1024,
      });
      expect(result.current.data?.mode).toBe('chunked');
      expect(result.current.data?.chunkSize).toBe(64 * 1024);
      expect(result.current.data?.rawBytes).toEqual(new Uint8Array([0x41, 0x42, 0x43, 0x44]));
      expect(result.current.data?.baseOffset).toBe(0n);

      await act(async () => {
        result.current.jumpToOffset('0x10000');
      });

      await waitFor(() => {
        expect(mocks.readFileRange).toHaveBeenNthCalledWith(2, {
          handleId: 'file:large',
          offset: 64n * 1024n,
          length: 64 * 1024,
        });
      });
      await waitFor(() => {
        expect(result.current.data?.activeOffset).toBe(64n * 1024n);
        expect(result.current.data?.baseOffset).toBe(64n * 1024n);
        expect(result.current.data?.rawBytes).toEqual(new Uint8Array([0x45, 0x46, 0x47, 0x48]));
      });
    });

    it('renders the returned bytes in the hex viewer', async () => {
      mocks.openFileHandle.mockResolvedValue({
        binding: viewerBinding,
        handleId: 'file:raw-only',
        size: 2n * 1024n * 1024n,
        mime: 'application/octet-stream',
      });
      mocks.readFileRange.mockResolvedValue({
        sourceRevision: viewerSource,
        offset: 0n,
        eof: false,
        data: new Uint8Array([0x4d, 0x5a, 0x00, 0xff]),
      });

      const { result } = renderHook(() => useFileViewer(fileReferenceMessage('file-raw-only')), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(result.current.data?.rawBytes.length).toBeGreaterThan(0);
      expect(result.current.data?.rawBytes).toEqual(new Uint8Array([0x4d, 0x5a, 0x00, 0xff]));

      render(
        createElement(HexViewer, {
          rawBytes: result.current.data!.rawBytes,
          baseOffset: result.current.data!.baseOffset,
          fileSize: result.current.data!.fileSize,
          activeOffset: result.current.data!.activeOffset,
        }),
      );

      expect(screen.getByText('00000000')).toBeDefined();
      expect([
        screen.getByTestId('hex-byte-0').textContent,
        screen.getByTestId('hex-byte-1').textContent,
        screen.getByTestId('hex-byte-2').textContent,
        screen.getByTestId('hex-byte-3').textContent,
      ]).toEqual(['4D', '5A', '00', 'FF']);
    });

    it('deduplicates overlapping range loads before React publishes loading state', async () => {
      mocks.openFileHandle.mockResolvedValue({
        binding: viewerBinding,
        handleId: 'file-range-dedupe',
        size: 3n * 1024n * 1024n,
        mime: 'application/octet-stream',
      });
      const nextRange = deferred<ViewerRangeResponse>();
      mocks.readFileRange
        .mockResolvedValueOnce(
          create(FileRangeSchema, { sourceRevision: viewerSource, offset: 0n, data: new Uint8Array([0x41]) }),
        )
        .mockReturnValueOnce(nextRange.promise);

      const { result } = renderHook(() => useFileViewer(fileReferenceMessage('file-range-dedupe')), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.data?.hasMoreAfter).toBe(true));
      act(() => {
        void result.current.loadNextRange();
        void result.current.loadNextRange();
      });

      expect(mocks.readFileRange).toHaveBeenCalledTimes(2);
      nextRange.resolve(
        create(FileRangeSchema, { sourceRevision: viewerSource, offset: 64n * 1024n, data: new Uint8Array([0x42]) }),
      );
      await waitFor(() => expect(result.current.data?.activeOffset).toBe(64n * 1024n));
    });

    it('records the bytes the backend actually returned instead of the requested length', async () => {
      mocks.openFileHandle.mockResolvedValue({
        binding: viewerBinding,
        handleId: 'file:short-read',
        size: 4096n,
        mime: 'application/octet-stream',
      });
      mocks.readFileRange.mockResolvedValue({
        sourceRevision: viewerSource,
        offset: 0n,
        eof: false,
        data: Uint8Array.from({ length: 100 }, (_, index) => index & 0xff),
      });

      const { result } = renderHook(() => useFileViewer(fileReferenceMessage('file:short-read')), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(mocks.readFileRange).toHaveBeenCalledWith({
        handleId: 'file:short-read',
        offset: 0n,
        length: 4096,
      });
      // A truncated response must not be recorded as the whole requested window: the
      // remaining bytes then look loaded and are never requested again.
      expect(result.current.data?.loadedRanges).toEqual([{ start: 0n, end: 100n }]);
      expect(result.current.data?.isFullyLoaded).toBe(false);
      expect(result.current.data?.hasMoreAfter).toBe(true);
    });

    it('clamps an oversized configured window to the transport maximum', async () => {
      localStorage.setItem(
        'Meow_Detective.localSettings',
        JSON.stringify({ hexChunkBytes: '4194304', maxViewerRangeLength: '8388608' }),
      );
      try {
        mocks.openFileHandle.mockResolvedValue({
          binding: viewerBinding,
          handleId: 'file:oversized-window',
          size: 3n * 1024n * 1024n,
          mime: 'application/octet-stream',
        });
        mocks.readFileRange.mockResolvedValue(
          create(FileRangeSchema, { sourceRevision: viewerSource, offset: 0n, data: new Uint8Array([0x41]) }),
        );

        const { result } = renderHook(() => useFileViewer(fileReferenceMessage('file:oversized-window')), {
          wrapper: createWrapper(),
        });

        await waitFor(() => expect(result.current.isSuccess).toBe(true));
        // The backend would silently shorten anything above 1 MiB, so the viewer must
        // never ask for more than that (otherwise windows drift by the clamped amount).
        expect(mocks.readFileRange).toHaveBeenCalledWith({
          handleId: 'file:oversized-window',
          offset: 0n,
          length: 1024 * 1024,
        });
        expect(result.current.data?.chunkSize).toBe(1024 * 1024);
      } finally {
        localStorage.removeItem('Meow_Detective.localSettings');
      }
    });

    it.each(['EVIDENCE_SESSION_EXPIRED', 'PREVIEW_SCOPE_CHANGED'])(
      'surfaces %s until an explicit refresh creates a new session',
      async (code) => {
        mocks.openFileHandle
          .mockResolvedValueOnce({
            binding: viewerBinding,
            handleId: 'file:stale-1',
            size: 2n * 1024n * 1024n,
            mime: undefined,
          })
          .mockResolvedValueOnce({
            binding: viewerBinding,
            handleId: 'file:stale-2',
            size: 2n * 1024n * 1024n,
            mime: undefined,
          });
        mocks.readFileRange
          .mockResolvedValueOnce(
            create(FileRangeSchema, { sourceRevision: viewerSource, offset: 0n, data: new Uint8Array([0x41]) }),
          )
          .mockRejectedValueOnce({
            code,
            message: 'evidence session has expired',
            category: 'validation',
            recoverable: true,
          })
          .mockResolvedValueOnce(
            create(FileRangeSchema, { sourceRevision: viewerSource, offset: 0n, data: new Uint8Array([0x42]) }),
          )
          .mockResolvedValueOnce(
            create(FileRangeSchema, {
              sourceRevision: viewerSource,
              offset: 64n * 1024n,
              data: new Uint8Array([0x43, 0x44]),
            }),
          );

        const { result } = renderHook(() => useFileViewer(fileReferenceMessage('file:stale')), {
          wrapper: createWrapper(),
        });

        await waitFor(() => expect(result.current.data?.hasMoreAfter).toBe(true));
        await act(async () => {
          await result.current.loadNextRange();
        });

        expect(mocks.openFileHandle).toHaveBeenCalledTimes(1);
        expect(result.current.data?.error).toBe('evidence session has expired');

        act(() => result.current.refetch());
        await waitFor(() => expect(result.current.data?.handle.handleId).toBe('file:stale-2'));
        expect(result.current.data?.baseOffset).toBe(0n);
        expect(result.current.data?.loadedRanges).toEqual([{ start: 0n, end: 1n }]);
        await act(async () => {
          await result.current.loadNextRange();
        });
        await waitFor(() => expect(result.current.data?.baseOffset).toBe(64n * 1024n));
        expect(mocks.openFileHandle).toHaveBeenCalledTimes(2);
        expect(mocks.readFileRange).toHaveBeenLastCalledWith({
          handleId: 'file:stale-2',
          offset: 64n * 1024n,
          length: 64 * 1024,
        });
        expect(result.current.data?.rawBytes).toEqual(new Uint8Array([0x43, 0x44]));
        expect(result.current.data?.error).toBeUndefined();
      },
    );

    it('surfaces the typed range error message instead of a generic placeholder', async () => {
      mocks.openFileHandle.mockResolvedValue({
        binding: viewerBinding,
        handleId: 'file:range-error',
        size: 2n * 1024n * 1024n,
        mime: undefined,
      });
      mocks.readFileRange
        .mockResolvedValueOnce(
          create(FileRangeSchema, { sourceRevision: viewerSource, offset: 0n, data: new Uint8Array([0x41]) }),
        )
        .mockRejectedValueOnce({
          code: 'COMMAND_READ_FILE_RANGE_FAILED',
          message: 'Unsupported filesystem layout',
          category: 'internal',
          recoverable: true,
        });

      const { result } = renderHook(() => useFileViewer(fileReferenceMessage('file:range-error')), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.data?.hasMoreAfter).toBe(true));
      await act(async () => {
        await result.current.loadNextRange();
      });

      await waitFor(() => expect(result.current.data?.error).toBe('Unsupported filesystem layout'));
    });

    it('closes the handle when the initial hex range fails', async () => {
      mocks.openFileHandle.mockResolvedValue({
        handleId: 'file:range-failed',
        size: 4096n,
        mime: 'application/octet-stream',
      });
      mocks.readFileRange.mockRejectedValue(new Error('range failed'));

      const { result } = renderHook(() => useFileViewer(fileReferenceMessage('file-range-failed')), {
        wrapper: createWrapper(),
      });

      await waitFor(() => expect(result.current.isError).toBe(true));
      expect(mocks.closeFileHandle).toHaveBeenCalledWith('file:range-failed');
    });
  });

  describe('useFileHandle', () => {
    it('does not dispose the live handle during StrictMode effect replay', async () => {
      mocks.openFileHandle
        .mockResolvedValueOnce({
          handleId: 'file:strict-replayed',
          size: 4096n,
          mime: 'application/octet-stream',
        })
        .mockResolvedValueOnce({
          handleId: 'file:strict-live',
          size: 4096n,
          mime: 'application/octet-stream',
        });

      const { result, unmount } = renderHook(() => useFileHandle(fileReferenceMessage('file-strict')), {
        wrapper: createStrictWrapper(),
      });

      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(result.current.data?.handleId).toBe('file:strict-live');
      expect(mocks.closeFileHandle).toHaveBeenCalledWith('file:strict-replayed');
      expect(mocks.closeFileHandle).not.toHaveBeenCalledWith('file:strict-live');
      unmount();
      await waitFor(() => expect(mocks.closeFileHandle).toHaveBeenCalledWith('file:strict-live'));
    });

    it('closes a handle that resolves after the hook was unmounted', async () => {
      const pending = deferred<{ handleId: string; size: bigint; mime: string }>();
      mocks.openFileHandle.mockReturnValue(pending.promise);

      const { unmount } = renderHook(() => useFileHandle(fileReferenceMessage('file-pending')), {
        wrapper: createWrapper(),
      });
      unmount();
      pending.resolve({
        handleId: 'file:late',
        size: 4096n,
        mime: 'application/octet-stream',
      });

      await waitFor(() => expect(mocks.closeFileHandle).toHaveBeenCalledWith('file:late'));
    });
  });
});
