import { COMMANDS } from './commands';
import { apiClient } from './client';
import type { SearchFileResultPage, SearchRequestOptions } from '@/types/models';
import {
  CaseSearchFilesRequestSchema,
  SearchFilesResponseSchema,
  SearchEntryType,
  SearchSortKey,
} from '@/gen/proto/meow/search/v1/search_pb';
import { FileSortDirection } from '@/gen/proto/meow/evidence/v1/catalog_pb';
import { requireFileReference } from '@/lib/evidence-reference';
import { protobufValue } from './protobuf';

function pageCount(value: bigint): number {
  if (value > BigInt(Number.MAX_SAFE_INTEGER)) throw new RangeError('Search page count exceeds the UI range');
  return Number(value);
}

export async function searchFiles(
  caseId: string,
  query: string,
  offset: number = 0,
  limit: number = 50,
  cursor?: string,
  options?: Partial<SearchRequestOptions>,
): Promise<SearchFileResultPage> {
  const response = await apiClient.requestProto(
    COMMANDS.search.SEARCH_FILES_REQUEST,
    CaseSearchFilesRequestSchema,
    {
      caseId,
      search: {
        query,
        offset: BigInt(offset),
        limit,
        cursor,
        matchPath: options?.matchPath ?? false,
        entryType: {
          any: SearchEntryType.ANY,
          file: SearchEntryType.FILE,
          directory: SearchEntryType.DIRECTORY,
        }[options?.entryType ?? 'any'],
        extensions: options?.extensions ?? [],
        dataSourceIds: options?.dataSourceIds ?? [],
        sortKey: {
          name: SearchSortKey.NAME,
          path: SearchSortKey.PATH,
          size: SearchSortKey.SIZE,
          modifiedAt: SearchSortKey.MODIFIED_AT,
        }[options?.sortKey ?? 'name'],
        sortDirection: options?.sortDirection === 'desc' ? FileSortDirection.DESC : FileSortDirection.ASC,
      },
    },
    SearchFilesResponseSchema,
  );
  const page = protobufValue(response.result);
  if (!page.coverage) throw new Error('Search coverage is required');
  return {
    ...page,
    total: pageCount(page.total),
    available: pageCount(page.available),
    tookMs: pageCount(page.tookMs),
    items: page.items.map((hit) => ({ ...hit, evidenceRef: requireFileReference(hit.evidenceRef) })),
    coverage: {
      ...page.coverage,
      expectedEntryCount: pageCount(page.coverage.expectedEntryCount),
      indexedEntryCount: pageCount(page.coverage.indexedEntryCount),
    },
  };
}
