import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ApiErrorDto } from '@/types/models';
import { FilePreviewKind } from '@/gen/proto/meow/viewer/v1/viewer_pb';
import { fileReferenceMessage } from '../../../support/file-reference-message';

const mocks = vi.hoisted(() => ({
  getFileMetadata: vi.fn(),
  useFileHandle: vi.fn(),
  useFileViewer: vi.fn(),
  useTextPreview: vi.fn(),
  useImagePreview: vi.fn(),
  useImageMetadata: vi.fn(),
  useMediaUrl: vi.fn(),
  useDocumentPreview: vi.fn(),
}));

vi.mock('@/features/files/hooks', () => mocks);
vi.mock('@/lib/api/files', () => ({ getFileMetadata: mocks.getFileMetadata }));

import { useFilePreview } from '@/features/files/hooks/use-file-preview';
import type { FileEntryRow } from '@/types/models';

const inert = () => ({
  data: undefined,
  error: null,
  isLoading: false,
  isError: false,
  refetch: vi.fn(),
  setJumpOffsetInput: vi.fn(),
  jumpToOffset: vi.fn(),
  loadNextRange: vi.fn(),
  loadPreviousRange: vi.fn(),
  clearRanges: vi.fn(),
});

const selectedFile: FileEntryRow = {
  id: 'file-1',
  path: '/evidence/picture.tif',
  name: 'picture.tif',
  entryType: 'file',
  size: 1024n,
  deleted: false,
  hidden: false,
  system: false,
  readOnly: false,
  archive: false,
  encrypted: false,
  evidenceRef: fileReferenceMessage('file-1', 'case-1'),
};

const error: ApiErrorDto = { code: 'E', message: 'boom', category: 'internal', recoverable: true };

function setQueries(options: {
  previewKind: 'image' | 'imageMetadataOnly';
  size?: bigint;
  handleError?: ApiErrorDto | null;
  documentError?: ApiErrorDto | null;
}) {
  mocks.useFileHandle.mockReturnValue({
    ...inert(),
    data: {
      handleId: 'handle-1',
      size: options.size ?? 1024n,
      previewKind: options.previewKind === 'image' ? FilePreviewKind.IMAGE : FilePreviewKind.IMAGE_METADATA_ONLY,
    },
    error: options.handleError ?? null,
  });
  for (const hook of [
    mocks.useFileViewer,
    mocks.useTextPreview,
    mocks.useImagePreview,
    mocks.useImageMetadata,
    mocks.useMediaUrl,
  ]) {
    hook.mockReturnValue(inert());
  }
  mocks.useDocumentPreview.mockReturnValue({ ...inert(), error: options.documentError ?? null });
}

describe('useFilePreview image gating', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('enables metadata and skips image preview for metadata-only images', () => {
    setQueries({ previewKind: 'imageMetadataOnly' });
    const { result } = renderHook(() => useFilePreview({ selectedFile, viewerTab: 'preview', caseId: 'case-1' }));

    expect(result.current.previewKind).toBe('imageMetadataOnly');
    expect(result.current.imageMetadataOnly).toBe(true);
    expect(result.current.imagePreviewOversized).toBe(false);
    expect(mocks.useFileHandle).toHaveBeenCalledWith(selectedFile.evidenceRef, true, 'case-1');
    expect(mocks.useImageMetadata).toHaveBeenCalledWith('handle-1', true, 'case-1', selectedFile.evidenceRef);
    expect(mocks.useImagePreview).toHaveBeenCalledWith('handle-1', false, 'case-1', selectedFile.evidenceRef);
    expect(result.current.previewError).toBeNull();
  });

  it('does not request image preview for files above the inline limit', () => {
    setQueries({ previewKind: 'image', size: 6n * 1024n * 1024n });
    const { result } = renderHook(() =>
      useFilePreview({
        selectedFile: { ...selectedFile, size: 6n * 1024n * 1024n },
        viewerTab: 'preview',
        caseId: 'case-1',
      }),
    );

    expect(result.current.imagePreviewOversized).toBe(true);
    expect(mocks.useImagePreview).toHaveBeenCalledWith('handle-1', false, 'case-1', selectedFile.evidenceRef);
    expect(mocks.useImageMetadata).toHaveBeenCalledWith('handle-1', true, 'case-1', selectedFile.evidenceRef);
  });

  it('requests image preview for files within the inline limit', () => {
    setQueries({ previewKind: 'image' });
    renderHook(() => useFilePreview({ selectedFile, viewerTab: 'preview', caseId: 'case-1' }));

    expect(mocks.useImagePreview).toHaveBeenCalledWith('handle-1', true, 'case-1', selectedFile.evidenceRef);
  });

  it('routes metadata-only errors to the handle instead of the document preview', () => {
    setQueries({ previewKind: 'imageMetadataOnly', documentError: error });
    const { result } = renderHook(() => useFilePreview({ selectedFile, viewerTab: 'preview', caseId: 'case-1' }));

    expect(result.current.previewError).toBeNull();
  });

  it('opens the selected file session when the text tab is already active', () => {
    setQueries({ previewKind: 'image' });
    const { rerender } = renderHook(
      ({ file }) => useFilePreview({ selectedFile: file, viewerTab: 'text', caseId: 'case-1' }),
      { initialProps: { file: selectedFile } },
    );
    expect(mocks.useFileHandle).toHaveBeenLastCalledWith(selectedFile.evidenceRef, true, 'case-1');
    expect(mocks.useTextPreview).toHaveBeenLastCalledWith('handle-1', true, 'case-1', selectedFile.evidenceRef);
    const nextFile = {
      ...selectedFile,
      id: 'file-2',
      evidenceRef: fileReferenceMessage('file-2', 'case-1'),
    };
    rerender({ file: nextFile });
    expect(mocks.useFileHandle).toHaveBeenLastCalledWith(nextFile.evidenceRef, true, 'case-1');
    expect(mocks.useTextPreview).toHaveBeenLastCalledWith('handle-1', true, 'case-1', nextFile.evidenceRef);
  });
});

describe('useFilePreview retry evidence binding', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setQueries({ previewKind: 'image' });
  });

  it('retries the active query when refreshed metadata still matches the pinned file', async () => {
    const refetch = vi.fn();
    mocks.useFileViewer.mockReturnValue({ ...inert(), error, isError: true, refetch });
    mocks.getFileMetadata.mockResolvedValue({ ...selectedFile, size: 2048n });
    const { result } = renderHook(() => useFilePreview({ selectedFile, viewerTab: 'hex', caseId: 'case-1' }));

    await act(async () => {
      result.current.onRetryPreview?.();
    });
    expect(mocks.getFileMetadata).toHaveBeenCalledOnce();
    expect(refetch).toHaveBeenCalledOnce();
    expect(mocks.useFileViewer).toHaveBeenLastCalledWith(selectedFile.evidenceRef, true, 'case-1');
  });

  it.each(['hex', 'text'] as const)(
    'keeps the old catalog selected when a %s retry gets a replacement with the same file ID',
    async (viewerTab) => {
      const replacement = {
        ...selectedFile,
        evidenceRef: fileReferenceMessage('file-1', 'case-1', 'source-a', 1n, 'catalog-2'),
      };
      const refetch = vi.fn();
      const failed = { ...inert(), error, isError: true, refetch };
      if (viewerTab === 'hex') mocks.useFileViewer.mockReturnValue(failed);
      else mocks.useTextPreview.mockReturnValue(failed);
      mocks.getFileMetadata.mockResolvedValue(replacement);
      const { result, rerender } = renderHook(
        ({ file }) => useFilePreview({ selectedFile: file, viewerTab, caseId: 'case-1' }),
        { initialProps: { file: selectedFile } },
      );

      expect(result.current.onRetryPreview).toBeTypeOf('function');
      await act(async () => {
        result.current.onRetryPreview?.();
      });
      expect(mocks.getFileMetadata).toHaveBeenCalledWith(selectedFile.evidenceRef);
      expect(mocks.useFileViewer).not.toHaveBeenCalledWith(replacement.evidenceRef, expect.any(Boolean), 'case-1');
      expect(mocks.useFileHandle).not.toHaveBeenCalledWith(replacement.evidenceRef, expect.any(Boolean), 'case-1');
      expect(mocks.useTextPreview).not.toHaveBeenCalledWith(
        expect.any(String),
        expect.any(Boolean),
        'case-1',
        replacement.evidenceRef,
      );
      expect(refetch).not.toHaveBeenCalled();
      expect(result.current.previewError?.code).toBe('EVIDENCE_BINDING_CHANGED');
      expect(result.current.onRetryPreview).toBeUndefined();

      rerender({ file: replacement });
      if (viewerTab === 'hex') {
        expect(mocks.useFileViewer).toHaveBeenLastCalledWith(replacement.evidenceRef, true, 'case-1');
      } else {
        expect(mocks.useFileHandle).toHaveBeenLastCalledWith(replacement.evidenceRef, true, 'case-1');
      }
      expect(result.current.previewError).toEqual(error);
    },
  );
});
