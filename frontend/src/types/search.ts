import type {
  SearchCoverage as Coverage,
  SearchFileHit as Hit,
  SearchFileResultPage as Page,
} from '@/gen/proto/meow/search/v1/search_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

export type SearchEntryType = 'any' | 'file' | 'directory';
export type SearchSortKey = 'name' | 'path' | 'size' | 'modifiedAt';
export type SearchSortDirection = 'asc' | 'desc';

export type SearchCoverage = Omit<Coverage, '$typeName' | 'expectedEntryCount' | 'indexedEntryCount'> & {
  expectedEntryCount: number;
  indexedEntryCount: number;
};

export type SearchFileHit = Omit<Hit, '$typeName' | 'evidenceRef'> & { evidenceRef: EvidenceRef };

export interface SearchRequestOptions {
  matchPath: boolean;
  entryType: SearchEntryType;
  extensions: string[];
  dataSourceIds: string[];
  sortKey: SearchSortKey;
  sortDirection: SearchSortDirection;
}

export type SearchFileResultPage = Omit<Page, '$typeName' | 'total' | 'available' | 'tookMs' | 'items' | 'coverage'> & {
  total: number;
  available: number;
  tookMs: number;
  items: SearchFileHit[];
  coverage: SearchCoverage;
};
