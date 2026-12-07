import { create } from '@bufbuild/protobuf';
import { beforeEach, describe, expect, it } from 'vitest';
import { SearchPhase, SearchStatusSchema } from '@/gen/proto/meow/preview/hex/v1/hex_pb';
import { hexSearchStatus } from '@/lib/api/preview-codec';
import { useHexSearchStore } from '@/stores/hex-search-store';
import type { HexSearchStatus } from '@/types/models';
import { fileReferenceMessage } from '../support/file-reference-message';

function status(taskId: string, phase = SearchPhase.RUNNING) {
  return hexSearchStatus(
    create(SearchStatusSchema, {
      taskId,
      fileRef: fileReferenceMessage('file'),
      phase,
      matches: [1n, 9n],
      scannedBytes: 20n,
      totalBytes: 100n,
    }),
  );
}

function pendingStatus() {
  let resolve!: (value: HexSearchStatus) => void;
  const promise = new Promise<HexSearchStatus>((complete) => {
    resolve = complete;
  });
  return { promise, resolve };
}

describe('hex search request ownership', () => {
  beforeEach(() => {
    useHexSearchStore.setState({ byFile: {} });
  });

  it('retains the latest query when an earlier start response arrives later', async () => {
    const store = useHexSearchStore.getState();
    const previous = pendingStatus();
    const previousSequence = store.beginSearch('file', 'hex', '41');
    const previousResponse = previous.promise.then((value) => store.applyStatus('file', previousSequence, value));
    const current = pendingStatus();
    const currentSequence = store.beginSearch('file', 'ascii', 'new');
    const currentResponse = current.promise.then((value) => store.applyStatus('file', currentSequence, value));
    current.resolve(status('current'));
    await currentResponse;
    previous.resolve(status('previous', SearchPhase.COMPLETED));
    await previousResponse;
    expect(useHexSearchStore.getState().byFile.file).toMatchObject({
      sequence: currentSequence,
      taskId: 'current',
      mode: 'ascii',
      pattern: 'new',
      phase: 'running',
    });
  });

  it('ignores polls with an earlier sequence or a different task identity', () => {
    const store = useHexSearchStore.getState();
    const previousSequence = store.beginSearch('file', 'hex', '41');
    store.applyStatus('file', previousSequence, status('previous'));
    const currentSequence = store.beginSearch('file', 'hex', '42');
    store.applyStatus('file', currentSequence, status('current'));
    store.setActiveIndex('file', 1);
    const current = useHexSearchStore.getState().byFile.file;
    store.applyStatus('file', previousSequence, status('previous', SearchPhase.COMPLETED));
    store.applyStatus('file', currentSequence, status('previous', SearchPhase.COMPLETED));
    expect(useHexSearchStore.getState().byFile.file).toBe(current);
    expect(current.activeIndex).toBe(1);
  });

  it('invalidates outstanding requests when cleared and ignores earlier cancellation completions', () => {
    const store = useHexSearchStore.getState();
    const previousSequence = store.beginSearch('file', 'hex', '41');
    store.reset('file', previousSequence);
    store.applyStatus('file', previousSequence, status('previous'));
    expect(useHexSearchStore.getState().byFile.file).toBeUndefined();
    const currentSequence = store.beginSearch('file', 'hex', '42');
    expect(currentSequence).toBeGreaterThan(previousSequence);
    store.applyStatus('file', currentSequence, status('current'));
    const current = useHexSearchStore.getState().byFile.file;
    store.failSearch('file', previousSequence, 'io_error');
    store.markCancelling('file', previousSequence);
    store.reset('file', previousSequence);
    expect(useHexSearchStore.getState().byFile.file).toBe(current);
  });

  it('preserves a cancellation request received before the start response', () => {
    const store = useHexSearchStore.getState();
    const sequence = store.beginSearch('file', 'hex', '41');
    store.markCancelling('file', sequence);
    store.applyStatus('file', sequence, status('current', SearchPhase.QUEUED));
    expect(useHexSearchStore.getState().byFile.file.phase).toBe('cancelling');
    store.applyStatus('file', sequence, status('current', SearchPhase.RUNNING));
    expect(useHexSearchStore.getState().byFile.file.phase).toBe('cancelling');
    store.applyStatus('file', sequence, status('current', SearchPhase.CANCELLED));
    expect(useHexSearchStore.getState().byFile.file.phase).toBe('cancelled');
  });
});
