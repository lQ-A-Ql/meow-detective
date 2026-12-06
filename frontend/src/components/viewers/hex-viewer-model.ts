export const BYTES_PER_ROW = 16;

export interface HexParsedLine {
  offset: string;
  offsetValue: bigint;
  bytes: Uint8Array;
}
export function formatOffset(offset: bigint) {
  return offset.toString(16).toUpperCase().padStart(8, '0');
}

export function formatByte(byte: number) {
  return byte.toString(16).toUpperCase().padStart(2, '0');
}

export function formatAsciiByte(byte: number) {
  return byte >= 32 && byte <= 126 ? String.fromCharCode(byte) : '.';
}

export function formatByteWindowLine(rawBytes: Uint8Array, rowIndex: number, baseOffset: bigint): HexParsedLine {
  const rowStart = rowIndex * BYTES_PER_ROW;
  return {
    offset: formatOffset(baseOffset + BigInt(rowStart)),
    offsetValue: baseOffset + BigInt(rowStart),
    bytes: rawBytes.subarray(rowStart, rowStart + BYTES_PER_ROW),
  };
}
