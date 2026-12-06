import { describe, expect, it } from 'vitest';
import { create } from '@bufbuild/protobuf';
import { FileHandleSchema, FileRangeSchema, type FileRange } from '@/gen/proto/meow/viewer/v1/viewer_pb';
import { SourceRevisionRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';
import {
  MAX_RETAINED_HEX_CHUNKS,
  retainHexChunk,
  retainedHexRanges,
  viewerRangeBelongsToSession,
} from '@/features/files/hooks/viewer-range';

describe('Viewer retained session ranges', () => {
  it('rejects an earlier A session after switching A to B to A', () => {
    const firstA = {};
    const currentA = {};
    const source = create(SourceRevisionRefSchema, { caseId: 'c', sourceId: 's', revision: 1n });
    const handle = create(FileHandleSchema, { binding: { capture: { source } } });
    const range = create(FileRangeSchema, { sourceRevision: source, data: new Uint8Array([1]) });
    expect(viewerRangeBelongsToSession(currentA, firstA, handle, range)).toBe(false);
    expect(viewerRangeBelongsToSession(currentA, currentA, handle, range)).toBe(true);
    for (const changed of [
      { ...source, caseId: 'another-case' },
      { ...source, sourceId: 'another-source' },
      { ...source, revision: 2n },
    ]) {
      expect(viewerRangeBelongsToSession(currentA, currentA, handle, { ...range, sourceRevision: changed })).toBe(
        false,
      );
    }
  });

  it('counts only ranges retained in the current byte cache', () => {
    let chunks: Record<string, FileRange> = {};
    for (let index = 0; index <= MAX_RETAINED_HEX_CHUNKS; index += 1) {
      chunks = retainHexChunk(
        chunks,
        create(FileRangeSchema, { offset: BigInt(index), data: new Uint8Array([index]) }),
      );
      expect(Object.keys(chunks).length).toBeLessThanOrEqual(MAX_RETAINED_HEX_CHUNKS);
    }
    expect(chunks['0']).toBeUndefined();
    expect(retainedHexRanges(chunks)).toEqual([{ start: 1n, end: 9n }]);
    expect(retainedHexRanges(chunks).some((range) => range.start === 0n && range.end >= 9n)).toBe(false);
    expect(Object.values(chunks).reduce((total, chunk) => total + chunk.data.length, 0)).toBe(8);
  });
});
