import {
  useFileHandle,
  useFileViewer,
  useImagePreview,
  useImageMetadata,
  useMediaUrl,
  useTextPreview,
  useDocumentPreview,
} from '@/features/files/hooks';
import i18n from '@/i18n';
import type { ApiErrorDto, FileEntryRow } from '@/types/models';
import type { FilePreviewKind, PreviewViewerTab } from '@/components/preview/FilePreviewTabs';
import { errorMessage, isApiErrorDto } from '@/lib/errors';
import { FilePreviewKind as ProtoPreviewKind } from '@/gen/proto/meow/viewer/v1/viewer_pb';

interface UseFilePreviewOptions {
  selectedFile: FileEntryRow | undefined;
  viewerTab: PreviewViewerTab;
  caseId?: string;
}

const IMAGE_PREVIEW_BYTES_LIMIT = 5 * 1024 * 1024;

function getPreviewKindFromHandle(value: ProtoPreviewKind | undefined): FilePreviewKind | undefined {
  switch (value) {
    case ProtoPreviewKind.IMAGE:
      return 'image';
    case ProtoPreviewKind.VIDEO:
      return 'video';
    case ProtoPreviewKind.AUDIO:
      return 'audio';
    case ProtoPreviewKind.DOCUMENT:
      return 'document';
    case ProtoPreviewKind.IMAGE_METADATA_ONLY:
      return 'imageMetadataOnly';
    default:
      return undefined;
  }
}

function normalizePreviewError(error: unknown): ApiErrorDto | null {
  if (!error) return null;
  if (isApiErrorDto(error)) return error;
  return {
    code: 'FILE_PREVIEW_FAILED',
    message: errorMessage(error, i18n.t('viewer.error.title')),
    category: 'internal',
    recoverable: true,
  };
}

export function useFilePreview({ selectedFile, viewerTab, caseId }: UseFilePreviewOptions) {
  const needsPreviewHandle = viewerTab === 'preview' && Boolean(selectedFile?.id);
  const needsMetadataHandle = viewerTab === 'metadata' && Boolean(selectedFile?.id);
  const handleQuery = useFileHandle(selectedFile?.id, needsPreviewHandle || needsMetadataHandle, caseId);
  const fileHandle = handleQuery.data;
  const detectedPreviewKind = getPreviewKindFromHandle(fileHandle?.previewKind);
  const previewKind = detectedPreviewKind;
  const imagePreviewOversized =
    detectedPreviewKind === 'image' && Boolean(selectedFile?.size && selectedFile.size > IMAGE_PREVIEW_BYTES_LIMIT);
  const hexPreviewEnabled = viewerTab === 'hex' && Boolean(selectedFile?.id);
  const textPreviewEnabled = viewerTab === 'text' && Boolean(selectedFile?.id);
  const imagePreviewEnabled =
    viewerTab === 'preview' && previewKind === 'image' && !imagePreviewOversized && Boolean(selectedFile?.id);
  const mediaPreviewEnabled =
    viewerTab === 'preview' && (previewKind === 'video' || previewKind === 'audio') && Boolean(selectedFile?.id);
  const documentPreviewEnabled = viewerTab === 'preview' && previewKind === 'document' && Boolean(selectedFile?.id);
  const viewerQuery = useFileViewer(selectedFile?.id, hexPreviewEnabled, caseId);
  const { data: viewer, setJumpOffsetInput, jumpToOffset, loadNextRange, loadPreviousRange } = viewerQuery;
  const textQuery = useTextPreview(selectedFile?.id, textPreviewEnabled, caseId);
  const imageQuery = useImagePreview(selectedFile?.id, imagePreviewEnabled, caseId);
  const imageMetadataQuery = useImageMetadata(
    selectedFile?.id,
    Boolean(selectedFile?.id) && (detectedPreviewKind === 'image' || detectedPreviewKind === 'imageMetadataOnly'),
    caseId,
  );
  const mediaQuery = useMediaUrl(selectedFile?.id, mediaPreviewEnabled, caseId);
  const documentQuery = useDocumentPreview(selectedFile?.id, documentPreviewEnabled, caseId);
  const activePreviewQuery =
    viewerTab === 'hex'
      ? viewerQuery
      : viewerTab === 'text'
        ? textQuery
        : viewerTab === 'metadata' || (viewerTab === 'preview' && (!previewKind || previewKind === 'imageMetadataOnly'))
          ? handleQuery
          : previewKind === 'image'
            ? imageQuery
            : previewKind === 'video' || previewKind === 'audio'
              ? mediaQuery
              : documentQuery;
  const previewError = normalizePreviewError(activePreviewQuery.error);
  const onRetryPreview =
    activePreviewQuery.isError && (viewerTab === 'hex' || previewError?.recoverable)
      ? () => {
          void activePreviewQuery.refetch();
        }
      : undefined;

  return {
    fileHandle,
    previewKind,
    imagePreviewOversized,
    imageMetadataOnly: detectedPreviewKind === 'imageMetadataOnly',
    hexPreviewEnabled,
    viewer,
    setJumpOffsetInput,
    jumpToOffset,
    loadNextRange,
    loadPreviousRange,
    textPreview: textQuery.data,
    imagePreview: imageQuery.data,
    imageMetadata: imageMetadataQuery.data,
    imageMetadataLoading: imageMetadataQuery.isLoading,
    imageMetadataError: normalizePreviewError(imageMetadataQuery.error),
    onRetryImageMetadata: imageMetadataQuery.isError
      ? () => {
          void imageMetadataQuery.refetch();
        }
      : undefined,
    mediaUrl: mediaQuery.data,
    documentPreview: documentQuery.data,
    previewError,
    onRetryPreview,
  };
}
