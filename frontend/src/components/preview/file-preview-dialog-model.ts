import type { FilePreviewDialogProps } from './FilePreviewDialog';

type PreviewModel = Omit<
  FilePreviewDialogProps,
  'onHexJumpInputChange' | 'onHexJump' | 'onLoadNextHexRange' | 'onLoadPreviousHexRange'
> & {
  setJumpOffsetInput: FilePreviewDialogProps['onHexJumpInputChange'];
  jumpToOffset: FilePreviewDialogProps['onHexJump'];
  loadNextRange: FilePreviewDialogProps['onLoadNextHexRange'];
  loadPreviousRange: FilePreviewDialogProps['onLoadPreviousHexRange'];
};

export function filePreviewDialogProps(model: PreviewModel): FilePreviewDialogProps {
  return {
    open: model.open,
    onOpenChange: model.onOpenChange,
    viewerTab: model.viewerTab,
    setViewerTab: model.setViewerTab,
    viewer: model.viewerTab === 'hex' ? model.viewer : undefined,
    fileHandle: model.fileHandle,
    previewKind: model.previewKind,
    onHexJumpInputChange: model.setJumpOffsetInput,
    onHexJump: model.jumpToOffset,
    onLoadNextHexRange: model.loadNextRange,
    onLoadPreviousHexRange: model.loadPreviousRange,
    textPreview: model.textPreview,
    imagePreview: model.imagePreview,
    imagePreviewOversized: model.imagePreviewOversized,
    imageMetadata: model.imageMetadata,
    mediaUrl: model.mediaUrl,
    documentPreview: model.documentPreview,
    selectedFile: model.selectedFile,
    previewError: model.previewError,
    onRetryPreview: model.onRetryPreview,
  };
}
