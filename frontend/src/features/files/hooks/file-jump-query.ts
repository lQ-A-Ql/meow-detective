import { getFileJumpContext } from '@/lib/api/files';
import type { FileSortDirection, FileSortKey } from '@/lib/file-sort';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';

export function fileJumpQuery(
  caseId: string | undefined,
  fileRef: EvidenceRef | undefined,
  showHidden = false,
  pageLimit = 500,
  sortKey: FileSortKey = 'name',
  sortDirection: FileSortDirection = 'asc',
) {
  return {
    queryKey: [
      'files',
      'jump-context',
      caseId ?? null,
      fileReferenceKey(fileRef),
      showHidden,
      pageLimit,
      sortKey,
      sortDirection,
    ],
    queryFn: async ({ signal }: { signal: AbortSignal }) => {
      const result = await getFileJumpContext(fileRef!, { showHidden, pageLimit, sortKey, sortDirection });
      signal.throwIfAborted();
      return result;
    },
    enabled: Boolean(caseId && fileRef),
    retry: false,
    staleTime: 5_000,
  };
}
