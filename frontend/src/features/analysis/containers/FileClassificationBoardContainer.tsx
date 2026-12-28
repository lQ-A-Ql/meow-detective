import { FileClassificationBoard } from '@/features/analysis/components/panels/FileClassificationBoard';
import { FilePreviewDialog } from '@/components/preview/FilePreviewDialog';
import { filePreviewDialogProps } from '@/components/preview/file-preview-dialog-model';
import { useFileClassificationBoardModel } from '@/features/analysis/use-file-classification-board-model';
import type { FileClassificationBoard as FileClassificationBoardData } from '@/types/models';

export function FileClassificationBoardContainer({ board }: { board?: FileClassificationBoardData }) {
  const model = useFileClassificationBoardModel();
  return (
    <>
      <FileClassificationBoard board={board} selectedFileId={model.selectedFileId} onSelect={model.selectRow} />
      <FilePreviewDialog {...filePreviewDialogProps(model)} />
    </>
  );
}
