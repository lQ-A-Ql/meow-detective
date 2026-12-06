export function minByteOffset(left: bigint, right: bigint): bigint {
  return left < right ? left : right;
}

export function maxByteOffset(left: bigint, right: bigint): bigint {
  return left > right ? left : right;
}

export function compareByteOffsets(left: bigint, right: bigint): number {
  return left < right ? -1 : left > right ? 1 : 0;
}

export function jsonByteOffset(value: number): bigint {
  if (!Number.isSafeInteger(value) || value < 0) {
    throw new RangeError('Byte offset is outside the supported JSON integer range');
  }
  return BigInt(value);
}
