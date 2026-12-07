import type { AttributeValue } from '@/gen/proto/meow/common/v1/attributes_pb';

export function attributeFields(values: Record<string, AttributeValue>): Record<string, unknown> {
  return Object.fromEntries(Object.entries(values).map(([name, value]) => [name, attributeValue(value)]));
}

function attributeValue(value: AttributeValue): unknown {
  switch (value.value.case) {
    case 'nullValue':
      return null;
    case 'text':
    case 'boolean':
    case 'unsignedInteger':
    case 'signedInteger':
    case 'real':
      return value.value.value;
    case 'list':
      return value.value.value.values.map(attributeValue);
    case 'object':
      return attributeFields(value.value.value.fields);
    default:
      throw new Error('Attribute value is required');
  }
}

export function displayCount(value: bigint): number {
  if (value > BigInt(Number.MAX_SAFE_INTEGER) || value < 0n) {
    throw new RangeError('Count exceeds the display range');
  }
  return Number(value);
}
