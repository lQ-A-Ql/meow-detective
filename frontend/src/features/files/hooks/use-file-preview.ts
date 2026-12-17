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
import { useMemo, useRef, useState } from 'react';
import { getFileMetadata } from '@/lib/api/files';
import { fileReferenceKey, sameFileReference } from '@/lib/evidence-reference';
import { changedViewerSource } from './viewer-range';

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

export function useFilePreview({ selectedFile: inputFile, viewerTab, caseId }: UseFilePreviewOptions) {
  const inputKey = `${caseId ?? ''}:${inputFile?.id ?? ''}:${fileReferenceKey(inputFile?.evidenceRef)}`;
  const owner = useMemo(() => ({ key: inputKey }), [inputKey]);
  const activeOwner = useRef(owner);
  activeOwner.current = owner;
  const [refreshed, setRefreshed] = useState<{ owner: typeof owner; file: FileEntryRow }>();
  const [refreshError, setRefreshError] = useState<{ owner: typeof owner; error: unknown }>();
  const selectedFile = refreshed?.owner === owner ? refreshed.file : inputFile;
  const needsPreviewHandle = (viewerTab === 'preview' || viewerTab === 'text') && Boolean(selectedFile?.id);
  const needsMetadataHandle = viewerTab === 'metadata' && Boolean(selectedFile?.id);
  const handleQuery = useFileHandle(selectedFile?.evidenceRef, needsPreviewHandle || needsMetadataHandle, caseId);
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
  const viewerQuery = useFileViewer(selectedFile?.evidenceRef, hexPreviewEnabled, caseId);
  const { data: viewer, setJumpOffsetInput, jumpToOffset, loadNextRange, loadPreviousRange } = viewerQuery;
  const textQuery = useTextPreview(fileHandle?.handleId, textPreviewEnabled, caseId, selectedFile?.evidenceRef);
  const imageQuery = useImagePreview(fileHandle?.handleId, imagePreviewEnabled, caseId, selectedFile?.evidenceRef);
  const imageMetadataQuery = useImageMetadata(
    fileHandle?.handleId,
    Boolean(selectedFile?.id) && (detectedPreviewKind === 'image' || detectedPreviewKind === 'imageMetadataOnly'),
    caseId,
    selectedFile?.evidenceRef,
  );
  const mediaQuery = useMediaUrl(fileHandle?.handleId, mediaPreviewEnabled, caseId, selectedFile?.evidenceRef);
  const documentQuery = useDocumentPreview(
    fileHandle?.handleId,
    documentPreviewEnabled,
    caseId,
    selectedFile?.evidenceRef,
  );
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
  const previewError = normalizePreviewError(
    refreshError?.owner === owner ? refreshError.error : activePreviewQuery.error,
  );
  const onRetryPreview =
    activePreviewQuery.isError &&
    previewError?.code !== 'EVIDENCE_BINDING_CHANGED' &&
    (viewerTab === 'hex' || previewError?.recoverable)
      ? () => {
          if (!selectedFile) return;
          if (viewerTab === 'hex') viewerQuery.clearRanges();
          setRefreshError(undefined);
          void getFileMetadata(selectedFile.evidenceRef)
            .then((file) => {
              if (activeOwner.current !== owner) return;
              if (!sameFileReference(file.evidenceRef, selectedFile.evidenceRef)) {
                setRefreshError({ owner, error: changedViewerSource() });
                return;
              }
              setRefreshed({ owner, file });
              void activePreviewQuery.refetch();
            })
            .catch((error: unknown) => {
              if (activeOwner.current === owner) setRefreshError({ owner, error });
            });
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
