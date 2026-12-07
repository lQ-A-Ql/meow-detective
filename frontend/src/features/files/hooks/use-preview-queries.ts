import { useQuery } from '@tanstack/react-query';
import { getDocumentPreview, getImageMetadata, getImagePreview, getTextPreview } from '@/lib/api/files';
import { PREVIEW_STALE_TIME } from './preview-constants';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';

export function useTextPreview(handleId?: string, enabled = true, caseId?: string, fileRef?: EvidenceRef) {
  const referenceKey = fileReferenceKey(fileRef);
  return useQuery({
    queryKey: ['files', 'text', caseId ?? null, referenceKey, handleId],
    enabled: Boolean(handleId) && enabled,
    retry: false,
    staleTime: PREVIEW_STALE_TIME,
    gcTime: 60_000,
    queryFn: () => getTextPreview(handleId!, 1024 * 1024),
  });
}

export function useImagePreview(handleId?: string, enabled = true, caseId?: string, fileRef?: EvidenceRef) {
  const referenceKey = fileReferenceKey(fileRef);
  return useQuery({
    queryKey: ['files', 'image', caseId ?? null, referenceKey, handleId],
    enabled: Boolean(handleId) && enabled,
    retry: false,
    staleTime: PREVIEW_STALE_TIME,
    gcTime: 60_000,
    queryFn: () => getImagePreview(handleId!),
  });
}

export function useImageMetadata(handleId?: string, enabled = true, caseId?: string, fileRef?: EvidenceRef) {
  const referenceKey = fileReferenceKey(fileRef);
  return useQuery({
    queryKey: ['files', 'image-metadata', caseId ?? null, referenceKey, handleId],
    enabled: Boolean(handleId) && enabled,
    retry: false,
    staleTime: PREVIEW_STALE_TIME,
    gcTime: 60_000,
    queryFn: () => getImageMetadata(handleId!),
  });
}

export function useDocumentPreview(handleId?: string, enabled = true, caseId?: string, fileRef?: EvidenceRef) {
  const referenceKey = fileReferenceKey(fileRef);
  return useQuery({
    queryKey: ['files', 'document', caseId ?? null, referenceKey, handleId],
    enabled: Boolean(handleId) && enabled,
    retry: false,
    staleTime: PREVIEW_STALE_TIME,
    gcTime: 60_000,
    queryFn: () => getDocumentPreview(handleId!),
  });
}
