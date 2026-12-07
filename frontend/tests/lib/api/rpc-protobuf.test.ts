import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { ErrorCategory, RpcErrorSchema } from '@/gen/proto/meow/common/v1/error_pb';
import { attributeInput } from '@/lib/api/attributes-codec';
import { protobufError } from '@/lib/api/protobuf';

describe('binary error details', () => {
  it('preserves safe details, full width integers, and the suggested action', () => {
    const details = {
      recovery: {
        status: 'failed',
        sequence: 18_446_744_073_709_551_615n,
        diagnostics: [{ code: 'sequenceGap' }],
      },
      signed: -9_223_372_036_854_775_808n,
    };
    const message = create(RpcErrorSchema, {
      category: ErrorCategory.PARSER,
      code: 'recoveryFailed',
      message: 'Registry recovery could not be completed',
      retryable: true,
      details: attributeInput(details),
      suggestion: 'Select the matching registry transaction logs',
    });
    const decoded = fromBinary(RpcErrorSchema, toBinary(RpcErrorSchema, message));
    expect(protobufError(decoded)).toEqual({
      category: 'parser',
      code: 'recoveryFailed',
      message: message.message,
      recoverable: true,
      details,
      suggestion: message.suggestion,
    });
  });

  it('preserves absent optional details and suggested actions', () => {
    const decoded = fromBinary(RpcErrorSchema, toBinary(RpcErrorSchema, create(RpcErrorSchema)));
    const error = protobufError(decoded);
    expect(error).not.toHaveProperty('details');
    expect(error).not.toHaveProperty('suggestion');
  });
});
