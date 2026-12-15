import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  CarvedArtifactPageSchema,
  CarvedRangeSchema,
  ReadCarvedArtifactRangeRequestSchema,
} from '@/gen/proto/meow/carving/actions/v1/actions_pb';
import { DigestAlgorithm, DigestScope, DigestStatus } from '@/gen/proto/meow/digest/v1/digest_pb';
import { DigestResultSchema, ListDigestResultsRequestSchema } from '@/gen/proto/meow/digest/v1/list_pb';
import { fileReferenceMessage } from '../../support/file-reference-message';

describe('carving and digest protobuf messages', () => {
  it('keeps arbitrary carved bytes and a full width address through binary encoding', () => {
    const bytes = Uint8Array.from({ length: 256 }, (_, index) => index);
    const message = create(CarvedRangeSchema, {
      artifactId: 'ds:source:artifact',
      offset: 18_446_744_073_709_551_615n,
      bytes,
      eof: true,
    });
    const encoded = toBinary(CarvedRangeSchema, message);
    const decoded = fromBinary(CarvedRangeSchema, encoded);
    expect(decoded.offset).toBe(18_446_744_073_709_551_615n);
    expect(decoded.bytes).toBeInstanceOf(Uint8Array);
    expect(decoded.bytes).toEqual(bytes);
    expect(encoded.byteLength).toBeLessThan(bytes.byteLength + 64);
  });

  it('uses the same artifact schema for task and search results with exact source identity', () => {
    const page = create(CarvedArtifactPageSchema, {
      items: [
        {
          artifactId: 'ds:source:artifact',
          sourceRevision: {
            caseId: 'case',
            sourceId: 'source',
            revision: 18_446_744_073_709_551_615n,
          },
          inputFingerprint: 'png-validator:metadata-fingerprint',
          offset: 9_007_199_254_740_993n,
          length: 18_446_744_073_709_551_615n,
          sha256: new Uint8Array(32).fill(0x9c),
        },
      ],
      nextCursor: 'cursor',
    });
    const decoded = fromBinary(CarvedArtifactPageSchema, toBinary(CarvedArtifactPageSchema, page));
    expect(decoded.items[0].$typeName).toBe('meow.carving.tasks.v1.CarvedArtifact');
    expect(decoded.items[0].sourceRevision).toEqual(page.items[0].sourceRevision);
    expect(decoded.items[0].offset).toBe(9_007_199_254_740_993n);
    expect(decoded.items[0].length).toBe(18_446_744_073_709_551_615n);
    expect(decoded.items[0].sha256).toEqual(new Uint8Array(32).fill(0x9c));
    expect(decoded.nextCursor).toBe('cursor');
  });

  it('preserves a hexadecimal input fingerprint separately from byte counts', () => {
    const fingerprint = 'b0c19076499f87a6'.repeat(4);
    const result = create(DigestResultSchema, {
      digest: {
        scope: DigestScope.FILE,
        algorithm: DigestAlgorithm.SHA256,
        value: 'f'.repeat(64),
        byteLength: 18_446_744_073_709_551_615n,
        status: DigestStatus.COMPLETED,
      },
      inputFingerprint: fingerprint,
      stale: true,
    });
    const decoded = fromBinary(DigestResultSchema, toBinary(DigestResultSchema, result));
    expect(decoded.inputFingerprint).toBe(fingerprint);
    expect(decoded.digest?.byteLength).toBe(18_446_744_073_709_551_615n);
    expect(decoded.stale).toBe(true);
  });

  it('preserves optional history filters and exact range request addresses', () => {
    const omitted = create(ListDigestResultsRequestSchema, { caseId: 'case', dataSourceId: 'source' });
    const fileRef = fileReferenceMessage('file-42', 'case', 'source', 1n, 'catalog-1');
    const present = create(ListDigestResultsRequestSchema, {
      caseId: 'case',
      dataSourceId: 'source',
      fileRef,
      partitionIndex: 0,
    });
    expect(
      fromBinary(ListDigestResultsRequestSchema, toBinary(ListDigestResultsRequestSchema, omitted)).fileRef,
    ).toBeUndefined();
    const decoded = fromBinary(ListDigestResultsRequestSchema, toBinary(ListDigestResultsRequestSchema, present));
    expect(decoded.fileRef).toEqual(fileRef);
    expect(decoded.partitionIndex).toBe(0);
    const request = create(ReadCarvedArtifactRangeRequestSchema, {
      caseId: 'case',
      artifactId: 'ds:source:artifact',
      offset: 9_007_199_254_740_993n,
      length: 65_536,
    });
    expect(
      fromBinary(ReadCarvedArtifactRangeRequestSchema, toBinary(ReadCarvedArtifactRangeRequestSchema, request)).offset,
    ).toBe(9_007_199_254_740_993n);
  });
});
