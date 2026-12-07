import type { MessageInitShape } from '@bufbuild/protobuf';
import type { AttributeValue, AttributeValueSchema } from '@/gen/proto/meow/common/v1/attributes_pb';

export function attributeFields(values: Record<string, AttributeValue>): Record<string, unknown> {
  return Object.fromEntries(Object.entries(values).map(([name, value]) => [name, attributeValue(value)]));
}

export function attributeValue(value: AttributeValue): unknown {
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

export function attributeInput(value: unknown): MessageInitShape<typeof AttributeValueSchema> {
  if (value === null) return { value: { case: 'nullValue', value: {} } };
  switch (typeof value) {
    case 'string':
      return { value: { case: 'text', value } };
    case 'boolean':
      return { value: { case: 'boolean', value } };
    case 'bigint':
      return { value: { case: value < 0n ? 'signedInteger' : 'unsignedInteger', value } };
    case 'number':
      if (!Number.isFinite(value)) throw new RangeError('Attribute number must be finite');
      if (!Number.isInteger(value)) return { value: { case: 'real', value } };
      if (!Number.isSafeInteger(value)) throw new RangeError('Attribute integer requires bigint');
      return {
        value: { case: value < 0 ? 'signedInteger' : 'unsignedInteger', value: BigInt(value) },
      };
    case 'object':
      return Array.isArray(value)
        ? { value: { case: 'list', value: { values: value.map(attributeInput) } } }
        : {
            value: {
              case: 'object',
              value: {
                fields: Object.fromEntries(Object.entries(value).map(([name, item]) => [name, attributeInput(item)])),
              },
            },
          };
    default:
      throw new TypeError('Attribute value must be a JSON value or bigint');
  }
}

export function displayCount(value: bigint): number {
  if (value > BigInt(Number.MAX_SAFE_INTEGER) || value < 0n) {
    throw new RangeError('Count exceeds the display range');
  }
  return Number(value);
}
