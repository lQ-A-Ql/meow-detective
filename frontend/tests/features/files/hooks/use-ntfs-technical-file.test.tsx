import { describe, expect, it } from 'vitest';
import { create, toBinary, fromBinary } from '@bufbuild/protobuf';
import { TechnicalFileResponseSchema, TechnicalFileSchema } from '@/gen/proto/meow/preview/ntfs/v1/ntfs_pb';
import { ntfsPreview } from '@/lib/api/preview-codec';
import { fileReferenceMessage } from '../../../support/file-reference-message';
import { ntfsTechnicalFile } from '../support/ntfs-technical';
import { EvidenceBindingSchema } from '@/gen/proto/meow/evidence/v1/binding_pb';

describe('NTFS technical file binary response', () => {
  it('keeps record identity and raw bytes above JavaScript integer precision', () => {
    const technical = create(TechnicalFileSchema, {
      ...ntfsTechnicalFile(2),
      inode: 9_007_199_254_740_993n,
      recordOffset: 18_446_744_073_709_551_615n,
      recordRaw: new Uint8Array([0, 255, 7]),
      binding: create(EvidenceBindingSchema, {
        capture: { source: { caseId: 'case', sourceId: 'source', revision: 1n }, acquisitionId: 'capture' },
        scopeFingerprint: new Uint8Array(32),
        generationIdentity: 'generation',
      }),
    });
    const input = create(TechnicalFileResponseSchema, { result: { case: 'value', value: technical } });
    const decoded = fromBinary(TechnicalFileResponseSchema, toBinary(TechnicalFileResponseSchema, input));
    const value = ntfsPreview(
      decoded.result.case === 'value'
        ? decoded.result.value
        : (() => {
            throw new Error('missing value');
          })(),
    );
    expect(value.inode).toBe(9_007_199_254_740_993n);
    expect(value.recordOffset).toBe(18_446_744_073_709_551_615n);
    expect(value.recordRaw).toEqual(new Uint8Array([0, 255, 7]));
    expect(value.attributes[0].dataRuns[0].clusterCount).toBe(1n);
  });

  it('constructs distinct complete file references for identical local identifiers', () => {
    const first = fileReferenceMessage('mft:0:42', 'case-a', 'source-a');
    const second = fileReferenceMessage('mft:0:42', 'case-b', 'source-b');
    expect(first).not.toEqual(second);
  });
});
