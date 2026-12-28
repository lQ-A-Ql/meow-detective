import { useCallback, useMemo, useState } from 'react';
import type { PreviewViewerTab } from '@/components/preview/FilePreviewTabs';
import { useCurrentCase } from '@/lib/query/case-session';
import { useFilePreview } from '@/features/files';
import { getDefaultFilePreviewTab } from '@/features/files';
import type { ClassifiedFileRow, FileEntryRow } from '@/types/models';
import { evidenceCaseId, evidenceRecordId, fileReferenceKey, requireFileReference } from '@/lib/evidence-reference';

const IMAGE_MAGIC_TYPES = new Set(['JPEG', 'PNG', 'GIF', 'BMP', 'WEBP', 'ICO']);

function toFileEntryRow(row: ClassifiedFileRow): FileEntryRow {
  const extension = row.name.includes('.') ? row.name.split('.').pop() : undefined;
  const evidenceRef = requireFileReference(row.evidenceRef);
  return {
    id: evidenceRecordId(evidenceRef),
    path: row.path,
    name: row.name,
    entryType: 'file',
    size: row.size,
    ext: extension,
    deleted: false,
    hidden: false,
    system: false,
    readOnly: false,
    archive: false,
    encrypted: false,
    evidenceRef,
  };
}

function defaultPreviewTab(row: ClassifiedFileRow, file: FileEntryRow): PreviewViewerTab {
  if (row.magicType && IMAGE_MAGIC_TYPES.has(row.magicType)) return 'preview';
  return getDefaultFilePreviewTab(file);
}

export function useFileClassificationBoardModel() {
  const currentCase = useCurrentCase();
  const caseId = currentCase.data?.id;
  const [selection, setSelection] = useState<ClassifiedFileRow>();
  const selected = selection?.evidenceRef && evidenceCaseId(selection.evidenceRef) === caseId ? selection : undefined;
  const [viewerTab, setViewerTab] = useState<PreviewViewerTab>('hex');
  const selectedFile = useMemo(() => (selected ? toFileEntryRow(selected) : undefined), [selected]);
  const preview = useFilePreview({
    selectedFile,
    viewerTab,
    caseId,
  });

  const selectRow = useCallback(
    (row: ClassifiedFileRow) => {
      if (!caseId || evidenceCaseId(requireFileReference(row.evidenceRef)) !== caseId) return;
      const file = toFileEntryRow(row);
      setViewerTab(defaultPreviewTab(row, file));
      setSelection(row);
    },
    [caseId],
  );

  return {
    ...preview,
    open: Boolean(selectedFile),
    onOpenChange(open: boolean) {
      if (!open) setSelection(undefined);
    },
    selectRow,
    selectedFile,
    selectedFileId: selected ? fileReferenceKey(selected.evidenceRef) : undefined,
    setViewerTab,
    viewerTab,
  };
}
