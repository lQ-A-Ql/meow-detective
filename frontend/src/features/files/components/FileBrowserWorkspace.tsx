import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { BrandEmptyState } from '@/components/brand';
import { InteractionLock } from '@/components/layout/InteractionLock';
import { FileBrowserInspector } from '@/features/files/components/FileBrowserInspector';
import { FileExtractionDialogs } from '@/features/files/components/FileExtractionDialogs';
import { FileListPanel } from '@/features/files/components/FileListPanel';
import { FileTreePanel } from '@/features/files/components/FileTreePanel';
import { FileVisibilityToggle } from '@/features/files/components/FileVisibilityToggle';
import { ImageMountControl } from '@/features/files/components/ImageMountControl';
import type { ImageMountModel } from '@/features/files/hooks/use-image-mount-model';
import type { useFileBrowserModel } from '@/features/files/use-file-browser-model';
import { WorkspaceCard } from '@/components/layout/WorkspaceCard';
import { NestedEvidenceStatus } from './NestedEvidenceStatus';

interface FileBrowserWorkspaceProps {
  model: ReturnType<typeof useFileBrowserModel>;
  mountModel: ImageMountModel;
  previewPanel?: ReactNode;
  bitLockerPanel?: ReactNode;
  bitLockerOverlay?: ReactNode;
}

/** Pure file-browser presentation surface. All evidence routing remains in the feature model. */
export function FileBrowserWorkspace({
  model,
  mountModel,
  previewPanel,
  bitLockerPanel,
  bitLockerOverlay,
}: FileBrowserWorkspaceProps) {
  const { t } = useTranslation();

  if (!model.currentCase) {
    return (
      <div className="flex flex-1 items-center justify-center bg-forensics-surface p-8">
        <BrandEmptyState
          title={t('fileBrowser.empty.title')}
          description={t('fileBrowser.empty.description')}
          className="max-w-xl"
        />
      </div>
    );
  }

  return (
    <div className="relative flex h-full w-full min-w-0 flex-1 flex-col bg-forensics-surface">
      <InteractionLock
        className="workspace-frame flex min-h-0 flex-1 overflow-hidden"
        locked={model.bitLocker.importing}
      >
        <WorkspaceCard
          className="shrink-0"
          style={{ width: `${model.treeWidth}px` }}
          aria-label={t('fileBrowser.tree.title')}
        >
          <FileTreePanel
            filteredTreeNodes={model.filteredTreeNodes}
            treeLoading={model.treeLoading}
            activeDirectoryId={model.activeDirectoryId}
            expandedIds={model.expandedIdSet}
            activeChildrenPage={model.activeChildrenPage}
            activeTreeChildrenLoaded={model.activeTreeChildrenLoaded}
            canLoadMoreTreeChildren={model.canLoadMoreTreeChildren}
            loadMoreActiveTreeChildren={model.loadMoreActiveTreeChildren}
            toggleDirectory={model.toggleDirectory}
            displayNodeName={model.displayNodeName}
            filterQuery={model.filterQuery}
            setFilterQuery={model.setFilterQuery}
            treeWidth={model.treeWidth}
            dataSources={model.dataSources}
            isResizing={model.isResizing}
            onResizeStart={model.onResizeStart}
            treeContainerRef={model.treeContainerRef}
            FILE_BROWSER_PAGE_LIMIT={model.FILE_BROWSER_PAGE_LIMIT}
          />
        </WorkspaceCard>
        <WorkspaceCard className="flex flex-1" aria-label={t('fileBrowser.list.title')}>
          <div className="flex min-h-0 min-w-0 flex-1 flex-col">
            <FileListPanel
              sortedRows={model.sortedRows}
              selectedFileId={model.selectedFileId}
              fileSortKey={model.fileSortKey}
              fileSortDirection={model.fileSortDirection}
              handleSort={model.handleSort}
              onActivateEntry={model.activateEntry}
              loadErrorText={model.directoryLoadErrorText}
              onRetryLoad={model.retryDirectoryLoad}
              loadContextKey={model.rowsContextKey}
              parentDirectory={model.parentDirectory}
              goToParentDirectory={model.goToParentDirectory}
              rowsPage={model.rowsPage}
              canGoToPreviousRows={model.canGoToPreviousRows}
              canGoToNextRows={model.canGoToNextRows}
              goToPreviousRows={model.goToPreviousRows}
              goToNextRows={model.goToNextRows}
              onExtractFile={model.fileExtraction.openForFile}
              onOpenNested={model.openNested}
              visibilityToggle={
                <FileVisibilityToggle checked={model.showHidden} onCheckedChange={model.setShowHidden} />
              }
              mountControl={<ImageMountControl model={mountModel} />}
            />
            {previewPanel}
          </div>
        </WorkspaceCard>
        <WorkspaceCard className="flex w-80 shrink-0" aria-label={t('inspectorKind.file')}>
          <FileBrowserInspector
            selectedFile={model.selectedFile}
            activeDirectoryPath={model.activeDirectoryPath}
            currentDirectory={model.currentDirectory}
            onExtractFile={model.fileExtraction.openForFile}
            extractionPending={model.fileExtraction.isExtracting}
            onViewTimeline={model.onViewTimeline}
            bitLockerPanel={bitLockerPanel}
            imageMetadata={model.imageMetadata}
            imageMetadataOnly={model.imageMetadataOnly}
            imageMetadataLoading={model.imageMetadataLoading}
            imageMetadataError={model.imageMetadataError}
            onRetryImageMetadata={model.onRetryImageMetadata}
            ntfsTechnical={model.ntfsTechnical}
            ntfsTechnicalEligible={model.ntfsTechnicalEligible}
            ntfsTechnicalLoading={model.ntfsTechnicalLoading}
            ntfsTechnicalErrorText={model.ntfsTechnicalErrorText}
            ntfsTechnicalUnsupported={model.ntfsTechnicalUnsupported}
            ntfsTechnicalRuns={model.ntfsTechnicalRuns}
            retryNtfsTechnical={model.retryNtfsTechnical}
            ntfsNavigation={model.ntfsNavigation}
            evidenceDigest={model.evidenceDigest}
            imageSteg={model.imageSteg}
          />
        </WorkspaceCard>
      </InteractionLock>
      {bitLockerOverlay}
      <NestedEvidenceStatus model={model.nestedEvidence} onOpenResult={model.openNestedResult} />
      <FileExtractionDialogs model={model.fileExtraction} />
    </div>
  );
}
