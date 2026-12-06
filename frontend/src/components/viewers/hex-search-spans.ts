export interface SearchSpan {
  start: number;
  end: number;
}

export function searchSpansForRow(
  ranges: ReadonlyArray<{ start: bigint; end: bigint }>,
  rowStart: bigint,
  rowEnd: bigint,
): SearchSpan[] {
  let low = 0;
  let high = ranges.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (ranges[middle].end <= rowStart) low = middle + 1;
    else high = middle;
  }
  const spans: SearchSpan[] = [];
  for (let i = low; i < ranges.length && ranges[i].start < rowEnd; i += 1) {
    const start = Number((rowStart > ranges[i].start ? rowStart : ranges[i].start) - rowStart);
    const end = Number((rowEnd < ranges[i].end ? rowEnd : ranges[i].end) - rowStart);
    if (end > start) spans.push({ start, end });
  }
  return spans;
}
