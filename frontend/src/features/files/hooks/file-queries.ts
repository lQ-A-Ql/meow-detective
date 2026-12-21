import { skipToken, useQueries, useQuery } from '@tanstack/react-query';
import { getFileChildren, getFileChildrenPage, getFileRows, getFileRowsPage, getFileTree } from '@/lib/api/files';
import type { FileSortKey, FileSortDirection } from '@/lib/file-sort';
import { fileReferenceKey } from '@/lib/evidence-reference';
import { fileJumpQuery } from './file-jump-query';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

export function useFileTree(showHidden = false, caseId?: string) {
  return useQuery({
    queryKey: ['files', 'tree', caseId ?? null, showHidden],
    queryFn: caseId ? () => getFileTree(caseId, showHidden) : skipToken,
    staleTime: 10_000, // reduced from Infinity to pick up post-import tree updates
    placeholderData: (previous, query) => (query?.queryKey[2] === (caseId ?? null) ? previous : undefined),
  });
}

export function useFileRows(directoryRef?: EvidenceRef, showHidden = false, caseId?: string) {
  return useQuery({
    queryKey: ['files', 'rows', caseId ?? null, fileReferenceKey(directoryRef), showHidden],
    queryFn: () => getFileRows(directoryRef!, showHidden),
    enabled: directoryRef !== undefined,
  });
}

export function useFileRowsPage(
  directoryRef?: EvidenceRef,
  offset = 0,
  limit = 500,
  showHidden = false,
  sortKey: FileSortKey = 'name',
  sortDirection: FileSortDirection = 'asc',
  caseId?: string,
) {
  return useQuery({
    queryKey: [
      'files',
      'rows-page',
      caseId ?? null,
      fileReferenceKey(directoryRef),
      offset,
      limit,
      showHidden,
      sortKey,
      sortDirection,
    ],
    queryFn: () => getFileRowsPage(directoryRef!, offset, limit, showHidden, sortKey, sortDirection),
    enabled: directoryRef !== undefined,
  });
}

export function useFileJumpContext(
  fileRef?: EvidenceRef,
  showHidden = false,
  pageLimit = 500,
  sortKey: FileSortKey = 'name',
  sortDirection: FileSortDirection = 'asc',
  caseId?: string,
) {
  return useQuery(fileJumpQuery(caseId, fileRef, showHidden, pageLimit, sortKey, sortDirection));
}

export function useFileChildren(directoryRef?: EvidenceRef, showHidden = false, caseId?: string) {
  return useQuery({
    queryKey: ['files', 'children', caseId ?? null, fileReferenceKey(directoryRef), showHidden],
    queryFn: () => getFileChildren(directoryRef!, showHidden),
    enabled: Boolean(directoryRef),
    staleTime: 60_000,
  });
}

export function useFileChildrenPage(
  directoryRef?: EvidenceRef,
  offset = 0,
  limit = 500,
  showHidden = false,
  caseId?: string,
) {
  return useQuery({
    queryKey: ['files', 'children-page', caseId ?? null, fileReferenceKey(directoryRef), offset, limit, showHidden],
    queryFn: () => getFileChildrenPage(directoryRef!, offset, limit, showHidden),
    enabled: Boolean(directoryRef),
    staleTime: 60_000,
  });
}

export interface FileChildrenBranchRequest {
  parentId: string;
  directoryRef: EvidenceRef;
  offset: number;
}

/**
 * Loads the children of every expanded tree branch, not just the active directory.
 *
 * Without this, expanding a branch programmatically (a search jump, nested-evidence
 * open, or a restored expansion after a page switch) left the intermediate levels
 * without children, so the deepest directory never rendered even though it was
 * expanded and selected - the tree "lost" the path. The queries share the
 * `children-page` cache entries with {@link useFileChildrenPage}, so a branch that was
 * already fetched by clicking it is never requested twice.
 */
export function useFileChildrenBranches(
  branches: readonly FileChildrenBranchRequest[],
  limit = 500,
  showHidden = false,
  caseId?: string,
) {
  return useQueries({
    queries: branches.map((branch) => ({
      queryKey: [
        'files',
        'children-page',
        caseId ?? null,
        fileReferenceKey(branch.directoryRef),
        branch.offset,
        limit,
        showHidden,
      ],
      queryFn: () => getFileChildrenPage(branch.directoryRef, branch.offset, limit, showHidden),
      staleTime: 60_000,
    })),
  });
}
