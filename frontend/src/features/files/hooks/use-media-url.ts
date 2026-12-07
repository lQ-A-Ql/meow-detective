import { useQuery } from '@tanstack/react-query';
import { getMediaUrl } from '@/lib/api/files';
import type { MediaPreview } from '@/types/models';
import { PREVIEW_STALE_TIME } from './preview-constants';
import { adoptPreviewHandle, usePreviewHandleOwner } from '../previewHandleOwner';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';

export function useMediaUrl(handleId?: string, enabled = true, caseId?: string, fileRef?: EvidenceRef) {
  const referenceKey = fileReferenceKey(fileRef);
  const owner = usePreviewHandleOwner(`${caseId ?? ''}:${referenceKey}:media`);
  return useQuery<MediaPreview | null, Error>({
    queryKey: ['files', 'media', caseId ?? null, referenceKey, handleId],
    enabled: Boolean(handleId) && enabled,
    retry: false,
    staleTime: PREVIEW_STALE_TIME,
    gcTime: 0,
    queryFn: async ({ signal }) => {
      const media = await getMediaUrl(handleId!);
      await adoptPreviewHandle(owner, media.handleId, signal);
      return { ...media, previewMode: 'protocol' };
    },
  });
}
