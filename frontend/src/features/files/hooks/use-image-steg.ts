import { useQuery } from '@tanstack/react-query';
import { imageStegForReference } from '@/lib/api/reference-preview';
import { errorMessage } from '@/lib/errors';
import type { ImageStegReport } from '@/types/viewer';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';

const IMAGE_STEG_GC_TIME = 30 * 60_000;

export interface ImageStegModel {
  report?: ImageStegReport;
  running: boolean;
  errorText?: string;
  run: () => void;
}

/**
 * Session-only steganalysis. The analysis runs only when the investigator
 * presses the button; results are never persisted to the case.
 */
export function useImageSteg(fileId?: string, caseId?: string, fileRef?: EvidenceRef): ImageStegModel {
  const referenceKey = fileReferenceKey(fileRef);
  const query = useQuery({
    queryKey: ['files', 'image-steg', caseId ?? null, referenceKey],
    enabled: false,
    retry: false,
    staleTime: Infinity,
    gcTime: IMAGE_STEG_GC_TIME,
    queryFn: async () => {
      if (!fileRef) return null;
      return await imageStegForReference(fileRef);
    },
  });

  return {
    report: query.data ?? undefined,
    running: query.isFetching,
    errorText: query.error ? errorMessage(query.error) : undefined,
    run: () => {
      if (!fileRef || query.isFetching) return;
      void query.refetch();
    },
  };
}
