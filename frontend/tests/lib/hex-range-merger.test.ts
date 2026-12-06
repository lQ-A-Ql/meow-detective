import { describe, expect, it } from 'vitest';
import { mergeLoadedRanges } from '@/lib/hex-range-merger';
import type { HexLoadedRange } from '@/types/viewer';

const cases: Array<[HexLoadedRange[], HexLoadedRange, HexLoadedRange[]]> = [
  [[], { start: 0n, end: 100n }, [{ start: 0n, end: 100n }]],
  [[{ start: 0n, end: 100n }], { start: 100n, end: 200n }, [{ start: 0n, end: 200n }]],
  [
    [
      { start: 0n, end: 100n },
      { start: 200n, end: 300n },
    ],
    { start: 50n, end: 250n },
    [{ start: 0n, end: 300n }],
  ],
  [
    [
      { start: 0n, end: 100n },
      { start: 200n, end: 300n },
    ],
    { start: 400n, end: 500n },
    [
      { start: 0n, end: 100n },
      { start: 200n, end: 300n },
      { start: 400n, end: 500n },
    ],
  ],
  [
    [
      { start: 1000n, end: 2000n },
      { start: 0n, end: 500n },
    ],
    { start: 500n, end: 1000n },
    [{ start: 0n, end: 2000n }],
  ],
  [[{ start: 1024n, end: 2048n }], { start: 0n, end: 3072n }, [{ start: 0n, end: 3072n }]],
];

describe('mergeLoadedRanges', () => {
  it.each(cases)('merges exact byte ranges %#', (ranges, next, expected) => {
    expect(mergeLoadedRanges(ranges, next)).toEqual(expected);
  });

  it('does not mutate input ranges', () => {
    const initial = [{ start: 0n, end: 100n }];
    expect(mergeLoadedRanges(initial, { start: 100n, end: 200n })).toEqual([{ start: 0n, end: 200n }]);
    expect(initial).toEqual([{ start: 0n, end: 100n }]);
  });

  it('preserves adjacent offsets beyond the JavaScript safe integer range', () => {
    const start = 9007199254740993n;
    expect(mergeLoadedRanges([{ start, end: start + 1n }], { start: start + 1n, end: start + 2n })).toEqual([
      { start, end: start + 2n },
    ]);
  });
});
