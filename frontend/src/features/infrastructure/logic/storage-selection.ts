import type { StorageInputSelection } from '@/lib/api/infrastructure';
import { storageRange } from './storage-range';

type RangeDraft = { start: string; length: string };
type Selection = ReadonlyMap<string, RangeDraft[]>;
type SelectionChange =
  | { key: string; type: 'select'; checked: boolean }
  | { key: string; type: 'add'; partition?: { offset: bigint; length: bigint } }
  | { key: string; type: 'edit'; index: number; field: keyof RangeDraft; value: string }
  | { key: string; type: 'remove'; index: number };

export function changeSelection(selection: Selection, change: SelectionChange) {
  const next = new Map(selection);
  const { key } = change;
  if (change.type === 'select') {
    if (change.checked) next.set(key, []);
    else next.delete(key);
    return next;
  }
  const ranges = selection.get(key)!;
  if (change.type === 'add') {
    const part = change.partition;
    const draft = part ? { start: String(part.offset), length: String(part.length) } : { start: '', length: '' };
    next.set(key, [...ranges, draft]);
  } else if (change.type === 'edit') {
    const edited = ranges.slice();
    edited[change.index] = { ...edited[change.index], [change.field]: change.value };
    next.set(key, edited);
  } else if (ranges.length === 1) {
    // An empty range list authorizes the entire disk.
    next.delete(key);
  } else {
    next.set(
      key,
      ranges.filter((_, index) => index !== change.index),
    );
  }
  return next;
}

export function selectedInputs(
  rows: { key: string; capture: StorageInputSelection['capture'] }[],
  selection: Selection,
) {
  const inputs: StorageInputSelection[] = [];
  let selectedCount = 0;
  for (const { key, capture } of rows) {
    const drafts = selection.get(key);
    if (!drafts) continue;
    selectedCount++;
    const ranges = authorizedRanges(drafts);
    if (ranges) inputs.push({ capture, ranges });
  }
  return { selectedCount, inputs: inputs.length === selectedCount ? inputs : undefined };
}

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
