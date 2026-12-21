import { describe, expect, it } from 'vitest';
import {
  SearchEntryType,
  CaseSearchFilesRequestSchema,
  SearchFilesResponseSchema,
  SearchSortKey,
} from '@/gen/proto/meow/search/v1/search_pb';
import { FileSortDirection } from '@/gen/proto/meow/evidence/v1/catalog_pb';
import { decodeProto, encodeProto, protobufValue } from '@/lib/api/protobuf';
import { requireFileReference } from '@/lib/evidence-reference';

describe('search binary messages', () => {
  it('preserves filters, pagination and explicit sort enums', () => {
    const request = decodeProto(
      CaseSearchFilesRequestSchema,
      encodeProto(CaseSearchFilesRequestSchema, {
        caseId: 'case-a',
        search: {
          query: 'report',
          matchPath: true,
          entryType: SearchEntryType.FILE,
          extensions: ['txt', 'log'],
          dataSourceIds: ['source'],
          sortKey: SearchSortKey.MODIFIED_AT,
          sortDirection: FileSortDirection.DESC,
          offset: 9_007_199_254_740_993n,
          limit: 25,
          cursor: 'v1.payload.digest',
        },
      }),
    );
    expect(request.caseId).toBe('case-a');
    expect(request.search?.offset).toBe(9_007_199_254_740_993n);
    expect(request.search?.cursor).toBe('v1.payload.digest');
    expect(request.search?.extensions).toEqual(['txt', 'log']);
    expect(request.search?.entryType).toBe(SearchEntryType.FILE);
    expect(request.search?.sortDirection).toBe(FileSortDirection.DESC);
  });

  it('preserves the search hit source revision and catalog generation', () => {
    const response = decodeProto(
      SearchFilesResponseSchema,
      encodeProto(SearchFilesResponseSchema, {
        result: {
          case: 'value',
          value: {
            items: [
              {
                evidenceRef: {
                  target: {
                    case: 'file',
                    value: {
                      generation: {
                        sourceRevision: { caseId: 'case', sourceId: 'source', revision: 7n },
                        generation: 'catalog-7',
                      },
                      fileEntryId: '42',
                    },
                  },
                },
              },
            ],
          },
        },
      }),
    );
    const reference = requireFileReference(protobufValue(response.result).items[0].evidenceRef);
    expect(reference.target.case).toBe('file');
    if (reference.target.case !== 'file') throw new Error('File reference required');
    expect(reference.target.value.generation?.sourceRevision?.revision).toBe(7n);
    expect(reference.target.value.generation?.generation).toBe('catalog-7');
  });
});
