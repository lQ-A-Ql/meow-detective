export function partitionLengthLabel(length: bigint, unknownLabel: string): string {
  return length > 0n ? length.toString() : unknownLabel;
}
