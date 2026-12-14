export function displayCount(value: bigint): number {
  if (value > BigInt(Number.MAX_SAFE_INTEGER) || value < 0n) {
    throw new RangeError('Count exceeds the display range');
  }
  return Number(value);
}
