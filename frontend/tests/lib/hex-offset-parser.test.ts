import { describe, expect, it } from 'vitest';
import { parseOffsetInput } from '@/lib/hex-offset-parser';

describe('parseOffsetInput', () => {
  it.each([
    ['0x1234', 0x1234n],
    ['0xabcd', 0xabcdn],
    ['0X1234', 0x1234n],
    ['0XABCD', 0xabcdn],
    ['0xAbCd', 0xabcdn],
    ['0xFFFFFFFF', 0xffffffffn],
    ['1234h', 0x1234n],
    ['abcdh', 0xabcdn],
    ['1234H', 0x1234n],
    ['ABCDH', 0xabcdn],
    ['AbCdH', 0xabcdn],
    ['1234', 1234n],
    ['0', 0n],
    ['999999', 999999n],
    ['ABCD', 0xabcdn],
    ['1a2b', 0x1a2bn],
    ['DEADBEEF', 0xdeadbeefn],
    ['  0x1234  ', 0x1234n],
    ['\t1234h\n', 0x1234n],
    ['0x0', 0n],
    ['0h', 0n],
    ['9007199254740991', 9007199254740991n],
    ['9007199254740993', 9007199254740993n],
    ['0xFFFFFFFFFFFFFFFF', 0xffffffffffffffffn],
    ['0x100000', 1048576n],
    ['3Ch', 60n],
  ] as const)('parses %s exactly', (input, expected) => {
    expect(parseOffsetInput(input)).toBe(expected);
  });

  it.each(['0x-1234', '0xGHIJ', 'GHIJh', '12 34h', '-1234', '', '   ', '\t\n', 'xyz', '12.34', '0x', 'h', '0x12z'])(
    'rejects %s',
    (input) => expect(parseOffsetInput(input)).toBeNull(),
  );
});
