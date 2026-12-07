import type { JsonValue } from '@bufbuild/protobuf';

export function mcpJsonValue(value: unknown): JsonValue {
  if (typeof value === 'bigint') return value.toString();
  if (value === null || typeof value === 'string' || typeof value === 'boolean' || typeof value === 'number') {
    return value;
  }
  if (Array.isArray(value)) return value.map(mcpJsonValue);
  if (typeof value === 'object') {
    return Object.fromEntries(Object.entries(value).map(([name, item]) => [name, mcpJsonValue(item)]));
  }
  throw new TypeError('MCP value cannot be represented as ProtoJSON');
}
