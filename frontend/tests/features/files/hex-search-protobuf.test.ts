import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { SearchPhase, SearchStatusResponseSchema, SearchStatusSchema } from '@/gen/proto/meow/preview/hex/v1/hex_pb';
import { protobufValue } from '@/lib/api/protobuf';
import { hexSearchStatus } from '@/lib/api/preview-codec';
import { useHexSearchStore } from '@/stores/hex-search-store';
import { fileReferenceMessage } from '../../support/file-reference-message';
import { fileReferenceKey } from '@/lib/evidence-reference';

describe('hex search Protobuf status', () => {
  it('preserves offsets above the numeric precision limit and updates one task', () => {
    const maximum = (1n << 64n) - 1n;
    const input = create(SearchStatusResponseSchema, {
      result: {
        case: 'value',
        value: {
          status: create(SearchStatusSchema, {
            taskId: 'task',
            fileId: 'file',
            phase: SearchPhase.RUNNING,
            scannedBytes: maximum - 1n,
            totalBytes: maximum,
            matches: [9_007_199_254_740_993n],
            fileRef: fileReferenceMessage('file'),
          }),
        },
      },
    });
    const decoded = fromBinary(SearchStatusResponseSchema, toBinary(SearchStatusResponseSchema, input));
    const value = protobufValue(decoded.result).status;
    const status = hexSearchStatus(value!);
    expect(status.totalBytes - status.scannedBytes).toBe(1n);
    expect(status.matches[0]).toBe(9_007_199_254_740_993n);
    useHexSearchStore.setState({ byFile: {} });
    const sequence = useHexSearchStore.getState().beginSearch('key', 'hex', '42');
    useHexSearchStore.getState().applyStatus('key', sequence, status);
    const matches = useHexSearchStore.getState().byFile.key.matches;
    useHexSearchStore.getState().applyStatus('key', sequence, { ...status, scannedBytes: maximum });
    expect(useHexSearchStore.getState().byFile.key.matches).toBe(matches);
  });

  it('rejects missing file identity and unknown task phases', () => {
    expect(() => hexSearchStatus(create(SearchStatusSchema, { phase: SearchPhase.UNSPECIFIED }))).toThrow();
    expect(() => hexSearchStatus(create(SearchStatusSchema, { phase: SearchPhase.COMPLETED }))).toThrow();
  });

  it('keeps match navigation separate for catalog revisions and ignores cleared results', () => {
    const reference = fileReferenceMessage('file');
    const nextReference = fileReferenceMessage('file');
    if (nextReference.target.case !== 'file') throw new Error('File reference required');
    nextReference.target.value.generation!.sourceRevision!.revision += 1n;
    const firstKey = fileReferenceKey(reference);
    const secondKey = fileReferenceKey(nextReference);
    useHexSearchStore.setState({ byFile: {} });
    const store = useHexSearchStore.getState();
    for (const [key, fileRef, taskId] of [
      [firstKey, reference, 'first'],
      [secondKey, nextReference, 'second'],
    ] as const) {
      const sequence = store.beginSearch(key, 'hex', '42');
      store.applyStatus(
        key,
        sequence,
        hexSearchStatus(
          create(SearchStatusSchema, {
            taskId,
            fileRef,
            phase: SearchPhase.COMPLETED,
            matches: [1n, 9n],
          }),
        ),
      );
    }
    store.setActiveIndex(secondKey, 1);
    expect(useHexSearchStore.getState().byFile[firstKey].activeIndex).toBe(0);
    expect(useHexSearchStore.getState().byFile[secondKey].activeIndex).toBe(1);
    const firstSequence = useHexSearchStore.getState().byFile[firstKey].sequence;
    store.reset(firstKey, firstSequence);
    store.applyStatus(
      firstKey,
      firstSequence,
      hexSearchStatus(
        create(SearchStatusSchema, {
          taskId: 'first',
          fileRef: reference,
          phase: SearchPhase.COMPLETED,
          matches: [1n],
        }),
      ),
    );
    expect(useHexSearchStore.getState().byFile[firstKey]).toBeUndefined();
  });
});
