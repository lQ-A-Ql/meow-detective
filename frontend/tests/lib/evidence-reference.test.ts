import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import {
  fileReferenceIdentity,
  fileReferenceKey,
  requireFileReference,
  sameFileReference,
} from '@/lib/evidence-reference';
import { fileReferenceMessage } from '../support/file-reference-message';

describe('file evidence reference', () => {
  it.each([9_007_199_254_740_993n, 18_446_744_073_709_551_615n])(
    'retains revision %s through the generated binary codec and query identity',
    (revision) => {
      const reference = fileReferenceMessage('file', 'case', 'source', revision, 'catalog');
      const decoded = fromBinary(EvidenceRefSchema, toBinary(EvidenceRefSchema, reference));
      expect(fileReferenceIdentity(decoded)).toEqual(['case', 'source', revision.toString(), 'catalog', 'file']);
      expect(sameFileReference(reference, decoded)).toBe(true);
      expect(fileReferenceKey(decoded)).toContain(revision.toString());
    },
  );

  it('compares every component even when local file identifiers match', () => {
    const reference = fileReferenceMessage('42', 'case-a', 'source-a', 7n, 'catalog-a');
    const different = [
      fileReferenceMessage('42', 'case-b', 'source-a', 7n, 'catalog-a'),
      fileReferenceMessage('42', 'case-a', 'source-b', 7n, 'catalog-a'),
      fileReferenceMessage('42', 'case-a', 'source-a', 8n, 'catalog-a'),
      fileReferenceMessage('42', 'case-a', 'source-a', 7n, 'catalog-b'),
      fileReferenceMessage('43', 'case-a', 'source-a', 7n, 'catalog-a'),
    ];
    for (const changed of different) {
      expect(sameFileReference(reference, changed)).toBe(false);
      expect(fileReferenceKey(reference)).not.toBe(fileReferenceKey(changed));
    }
  });

  it('requires a complete file target before producing navigation or query keys', () => {
    const incomplete = [
      create(EvidenceRefSchema),
      create(EvidenceRefSchema, { target: { case: 'file', value: {} } }),
      fileReferenceMessage('file', 'case', 'source', 0n),
      fileReferenceMessage('', 'case', 'source'),
      fileReferenceMessage('file', '', 'source'),
      fileReferenceMessage('file', 'case', ''),
      fileReferenceMessage('file', 'case', 'source', 1n, ''),
    ];
    expect(() => requireFileReference(undefined)).toThrow();
    for (const reference of incomplete) {
      expect(() => fileReferenceKey(reference)).toThrow();
      expect(() => requireFileReference(reference)).toThrow();
    }
  });
});
