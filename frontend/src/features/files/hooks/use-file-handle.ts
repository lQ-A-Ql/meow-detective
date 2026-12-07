import { useQuery } from '@tanstack/react-query';
import { openFileHandle } from '@/lib/api/files';
import { adoptPreviewHandle, usePreviewHandleOwner } from '../previewHandleOwner';
import { PREVIEW_STALE_TIME } from './preview-constants';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';

export function useFileHandle(fileRef?: EvidenceRef, enabled = true, caseId?: string) {
  const referenceKey = fileReferenceKey(fileRef);
  const owner = usePreviewHandleOwner(`${caseId ?? ''}:${referenceKey}:handle`);
  const query = useQuery({
    queryKey: ['files', 'handle', caseId ?? null, referenceKey],
    enabled: Boolean(fileRef) && enabled,
    retry: false,
    staleTime: PREVIEW_STALE_TIME,
    gcTime: 0,
    queryFn: async ({ signal }) => {
      const handle = await openFileHandle(fileRef!);
      await adoptPreviewHandle(owner, handle.handleId, signal);
      return handle;
    },
  });
  return query;
}
