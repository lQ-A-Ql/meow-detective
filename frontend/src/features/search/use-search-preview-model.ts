import { useCallback, useMemo, useState } from 'react';
import type { PreviewViewerTab } from '@/components/preview/FilePreviewTabs';
import { useFilePreview } from '@/features/files';
import { getDefaultFilePreviewTab } from '@/features/files';
import type { FileEntryRow, SearchFileHit } from '@/types/models';
import { evidenceRecordId, requireFileReference } from '@/lib/evidence-reference';

function toFileEntryRow(hit: SearchFileHit): FileEntryRow {
  const evidenceRef = requireFileReference(hit.evidenceRef);
  return {
    id: evidenceRecordId(evidenceRef),
    path: hit.path,
    name: hit.name,
    entryType: hit.entryType === 'directory' ? 'directory' : 'file',
    size: hit.size,
    ext: hit.extension,
    modifiedAt: hit.modifiedAt,
    deleted: hit.deleted,
    hidden: hit.hidden,
    system: hit.system,
    // SearchFileHit does not carry attribute bits; default to unset.
    readOnly: false,
    archive: false,
    encrypted: hit.encrypted,
    evidenceRef,
  };
}

export function useSearchPreviewModel(caseId?: string) {
  const [selection, setSelection] = useState<{ caseId?: string; hit?: SearchFileHit }>({ caseId });
  const previewHit = selection.caseId === caseId ? selection.hit : undefined;
  const [viewerTab, setViewerTab] = useState<PreviewViewerTab>('metadata');
  const selectedFile = useMemo(() => (previewHit ? toFileEntryRow(previewHit) : undefined), [previewHit]);
  const previewableFile = selectedFile?.entryType === 'file' ? selectedFile : undefined;
  const preview = useFilePreview({
    selectedFile: previewableFile,
    viewerTab,
    caseId,
  });

  const openHit = useCallback(
    (hit: SearchFileHit) => {
      const file = toFileEntryRow(hit);
      setViewerTab(getDefaultFilePreviewTab(file));
      setSelection({ caseId, hit });
    },
    [caseId],
  );
  const onOpenChange = useCallback(
    (open: boolean) => {
      if (!open) setSelection({ caseId });
    },
    [caseId],
  );

  return {
    ...preview,
    open: Boolean(previewHit),
    onOpenChange,
    openHit,
    selectedFile,
    setViewerTab,
    viewerTab,
  };
}

export type SearchPreviewModel = ReturnType<typeof useSearchPreviewModel>;
