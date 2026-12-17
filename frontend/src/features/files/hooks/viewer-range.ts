import type { HexLoadedRange, ViewerHandle, ViewerRangeResponse } from '@/types/models';
import { clampViewerRangeLength } from '@/lib/preview-limits';
import { mergeLoadedRanges } from '@/lib/hex-range-merger';
import { compareByteOffsets, maxByteOffset, minByteOffset } from '@/lib/byte-offset';
import i18n from '@/i18n';

/**
 * Chunks retained per open hex viewer. The hook's state survives preview-tab switches, so the map needs an
 * explicit bound (chunks furthest from the viewed offset are evicted first).
 */
export const MAX_RETAINED_HEX_CHUNKS = 8;

export function getHexWindowSize(fileSize: bigint, maxViewerRangeLength: number, hexChunkBytes: number) {
  return fileSize <= BigInt(maxViewerRangeLength) ? Number(fileSize) : hexChunkBytes;
}

/**
 * Requested window length, clamped to what one IPC range request may ask for. The
 * backend clamps anything longer, and a caller that keeps the requested (not the
 * returned) length would mark unloaded bytes as loaded.
 */
export function clampRequestedRangeLength(length: number) {
  return clampViewerRangeLength(length);
}

/**
 * Base offset of the loaded window that contains `activeOffset`. Normally the window is
 * aligned to the configured chunk size, but a short read (end of file, or a truncated
 * backend response) shifts the windows, so the closest loaded offset wins.
 */
export function resolveWindowBaseOffset(
  activeOffset: bigint,
  chunkSize: number,
  loadedChunks: Record<string, ViewerRangeResponse>,
) {
  const length = BigInt(chunkSize);
  let base = (activeOffset / length) * length;
  for (const key of Object.keys(loadedChunks)) {
    const offset = BigInt(key);
    if (offset <= activeOffset && offset > base) base = offset;
  }
  return base;
}

export function retainedHexRanges(chunks: Record<string, ViewerRangeResponse>): HexLoadedRange[] {
  return Object.values(chunks).reduce<HexLoadedRange[]>(
    (ranges, chunk) =>
      mergeLoadedRanges(ranges, { start: chunk.offset, end: chunk.offset + BigInt(chunk.data.length) }),
    [],
  );
}

export function retainHexChunk(
  chunks: Record<string, ViewerRangeResponse>,
  incoming: ViewerRangeResponse,
): Record<string, ViewerRangeResponse> {
  const next = { ...chunks, [incoming.offset.toString()]: incoming };
  const offsets = Object.keys(next).map(BigInt);
  if (offsets.length <= MAX_RETAINED_HEX_CHUNKS) return next;
  const retained = offsets
    .sort((left, right) =>
      compareByteOffsets(
        maxByteOffset(left, incoming.offset) - minByteOffset(left, incoming.offset),
        maxByteOffset(right, incoming.offset) - minByteOffset(right, incoming.offset),
      ),
    )
    .slice(0, MAX_RETAINED_HEX_CHUNKS);
  return Object.fromEntries(retained.map((offset) => [offset.toString(), next[offset.toString()]]));
}

export function viewerRangeBelongsToSession(
  current: object,
  requested: object,
  handle: ViewerHandle,
  range: ViewerRangeResponse,
): boolean {
  const expected = handle.binding?.capture?.source;
  const actual = range.sourceRevision;
  return (
    current === requested &&
    expected !== undefined &&
    actual !== undefined &&
    expected.caseId === actual.caseId &&
    expected.sourceId === actual.sourceId &&
    expected.revision === actual.revision
  );
}
export function changedViewerSource() {
  return {
    code: 'EVIDENCE_BINDING_CHANGED',
    category: 'validation' as const,
    message: i18n.t('viewer.error.evidenceChanged'),
    recoverable: false,
  };
}
