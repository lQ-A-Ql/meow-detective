import { ErrorCategory, type RpcError } from '@/gen/proto/meow/common/v1/error_pb';
import type { ApiErrorDto } from '@/types/models';
import {
  create,
  fromBinary,
  toBinary,
  type DescMessage,
  type MessageInitShape,
  type MessageShape,
} from '@bufbuild/protobuf';

export function encodeProto<Schema extends DescMessage>(schema: Schema, input: MessageInitShape<Schema>): Uint8Array {
  return toBinary(schema, create(schema, input));
}

export function decodeProto<Schema extends DescMessage>(schema: Schema, input: Uint8Array): MessageShape<Schema> {
  return fromBinary(schema, input);
}

const categories: Record<ErrorCategory, NonNullable<ApiErrorDto['category']>> = {
  [ErrorCategory.UNSPECIFIED]: 'internal',
  [ErrorCategory.VALIDATION]: 'validation',
  [ErrorCategory.UNSUPPORTED]: 'unsupported',
  [ErrorCategory.IO]: 'io',
  [ErrorCategory.PARSER]: 'parser',
  [ErrorCategory.SECURITY]: 'security',
  [ErrorCategory.EXTERNAL]: 'external',
  [ErrorCategory.TIMEOUT]: 'timeout',
  [ErrorCategory.CANCELLED]: 'cancelled',
  [ErrorCategory.INTERNAL]: 'internal',
};

export function protobufValue<Value>(
  result: { case: 'value'; value: Value } | { case: 'error'; value: RpcError } | { case: undefined; value?: undefined },
): Value {
  if (result.case === 'value') return result.value;
  if (result.case === 'error') {
    const error: ApiErrorDto = {
      code: result.value.code,
      message: result.value.message,
      category: categories[result.value.category],
      recoverable: result.value.retryable,
    };
    throw error;
  }
  throw new Error('Protobuf response has no result');
}
