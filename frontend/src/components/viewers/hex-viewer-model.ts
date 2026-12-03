export const BYTES_PER_ROW = 16;

export interface HexParsedLine {
  offset: string;
  offsetValue: number;
  bytes: number[];
}
export function formatOffset(offset: number) {
  return offset.toString(16).toUpperCase().padStart(8, '0');
}

export function formatByte(byte: number) {
  return byte.toString(16).toUpperCase().padStart(2, '0');
}

export function formatAsciiByte(byte: number) {
  return byte >= 32 && byte <= 126 ? String.fromCharCode(byte) : '.';
}

export function formatByteWindowLine(rawBytes: number[], rowIndex: number, baseOffset: number): HexParsedLine {
  const rowStart = rowIndex * BYTES_PER_ROW;
  return {
    offset: formatOffset(baseOffset + rowStart),
    offsetValue: baseOffset + rowStart,
    bytes: rawBytes.slice(rowStart, rowStart + BYTES_PER_ROW),
  };
}
