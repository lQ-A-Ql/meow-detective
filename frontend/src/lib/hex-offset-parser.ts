/**
 * Parse hex/decimal offset input from user.
 *
 * Supports multiple formats:
 * - Hex with 0x prefix: "0x1234", "0xABCD"
 * - Intel hex suffix: "1234h", "ABCDh"
 * - Decimal: "1234"
 * - Bare hex: "ABCD" (detected if contains [a-fA-F])
 *
 * @param input - User input string
 * @returns Parsed offset as non-negative integer, or null if invalid
 */
export function parseOffsetInput(input: string): bigint | null {
  const trimmed = input.trim();
  if (!trimmed) {
    return null;
  }

  // Hex with 0x prefix
  if (/^0x[0-9a-f]+$/i.test(trimmed)) {
    return BigInt(trimmed);
  }

  // Intel hex suffix (1234h)
  if (/^[0-9a-f]+h$/i.test(trimmed)) {
    return BigInt(`0x${trimmed.slice(0, -1)}`);
  }

  // Pure decimal (digits only)
  if (/^[0-9]+$/.test(trimmed)) {
    return BigInt(trimmed);
  }

  // Bare hex (contains a-f, no prefix/suffix)
  if (/^[0-9a-f]+$/i.test(trimmed)) {
    return BigInt(`0x${trimmed}`);
  }

  return null;
}
