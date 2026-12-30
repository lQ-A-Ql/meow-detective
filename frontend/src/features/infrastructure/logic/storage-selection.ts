import { storageRange } from './storage-range';

export type RangeDraft = { start: string; length: string };

export function authorizedRanges(drafts: RangeDraft[]) {
  const ranges: { start: bigint; length: bigint }[] = [];
  for (const draft of drafts) {
    const range = storageRange(draft.start, draft.length);
    if (!range) return undefined;
    ranges.push(range);
  }
  ranges.sort((a, b) => (a.start < b.start ? -1 : a.start > b.start ? 1 : 0));
  if (ranges.some((range, i) => i > 0 && ranges[i - 1].start + ranges[i - 1].length > range.start)) return undefined;
  return ranges;
}
