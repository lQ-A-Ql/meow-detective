import { FileBrowserWorkspace } from '@/features/files/components/FileBrowserWorkspace';
import { BitLockerCatalogImportOverlayController } from '@/features/files/containers/BitLockerCatalogImportOverlayController';
import { BitLockerVolumePanelController } from '@/features/files/containers/BitLockerVolumePanelController';
import { FilePreviewPanelController } from '@/features/files/containers/FilePreviewPanelController';
import { useImageMountModel } from '@/features/files/hooks/use-image-mount-model';
import { useFileBrowserModel } from '@/features/files/use-file-browser-model';

export function FileBrowserContainer() {
  const model = useFileBrowserModel();
  const mountModel = useImageMountModel();
  return (
    <FileBrowserWorkspace
      model={model}
      mountModel={mountModel}
      previewPanel={
        <FilePreviewPanelController
          viewerTab={model.viewerTab}
          setViewerTab={model.setViewerTab}
          viewer={model.hexPreviewEnabled ? model.viewer : undefined}
          fileHandle={model.fileHandle}
          previewKind={model.previewKind}
          imagePreviewOversized={model.imagePreviewOversized}
          onHexJumpInputChange={model.setJumpOffsetInput}
          onHexJump={model.jumpToOffset}
          onLoadNextHexRange={model.loadNextRange}
          onLoadPreviousHexRange={model.loadPreviousRange}
          textPreview={model.textPreview}
          imagePreview={model.imagePreview}
          imageMetadata={model.imageMetadata}
          mediaUrl={model.mediaUrl}
          documentPreview={model.documentPreview}
          selectedFile={model.selectedFile}
          previewError={model.previewError}
          onRetryPreview={model.onRetryPreview}
        />
      }
      bitLockerPanel={
        model.bitLockerPartition && model.bitLocker ? (
          <BitLockerVolumePanelController
            key={model.bitLockerTargetKey}
            partition={model.bitLockerPartition}
            model={model.bitLocker}
          />
        ) : null
      }
      bitLockerOverlay={
        model.bitLocker.catalogImport ? (
          <BitLockerCatalogImportOverlayController lifecycle={model.bitLocker.catalogImport} />
        ) : null
      }
    />
  );
}
