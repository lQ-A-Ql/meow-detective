import { describe, expect, it } from 'vitest';
import { ErrorCategory, RpcErrorSchema } from '@/gen/proto/meow/common/v1/error_pb';
import { attributeInput } from '@/lib/api/attributes-codec';
import { encodeProto, decodeProto, protobufError } from '@/lib/api/protobuf';
import { recoveryFailureDetails } from '@/features/registry-browser/recovery-model';

function report() {
  return {
    status: 'failed',
    basePrimarySequence: 4_294_967_295,
    baseSecondarySequence: 11,
    baseChecksumValid: true,
    appliedEntries: 0,
    appliedPages: 0,
    baseSha256: null,
    resultSha256: null,
    resultSequence: null,
    diagnosticCodes: ['logHashMismatch'],
    logs: [
      {
        slot: 'log1',
        status: 'invalid',
        appliedEntries: 0,
        appliedPages: 0,
        fileId: 'ds:source:log1',
        evidencePath: 'Windows/System32/config/SOFTWARE.LOG1',
        byteLength: 18_446_744_073_709_551_615n,
        sha256: 'ab'.repeat(32),
        format: 'hvle',
        firstSequence: 11,
        lastSequence: 4_294_967_295,
        diagnosticCode: 'logHashMismatch',
      },
      {
        slot: 'log2',
        status: 'missing',
        appliedEntries: 0,
        appliedPages: 0,
        fileId: null,
        evidencePath: null,
        byteLength: null,
        sha256: null,
        format: null,
        firstSequence: null,
        lastSequence: null,
        diagnosticCode: null,
      },
    ],
  };
}

function error(recovery: unknown) {
  const message = decodeProto(
    RpcErrorSchema,
    encodeProto(RpcErrorSchema, {
      category: ErrorCategory.PARSER,
      code: 'recoveryFailed',
      message: 'Registry recovery failed',
      retryable: true,
      suggestion: 'Inspect the source logs',
      details: attributeInput({ recovery }),
    }),
  );
  return protobufError(message);
}

describe('registry recovery error details', () => {
  it('converts binary uint32 counters and preserves uint64 lengths and diagnostics', () => {
    const value = error(report());
    const recovery = recoveryFailureDetails(value)!;
    expect(recovery.basePrimarySequence).toBe(4_294_967_295);
    expect(typeof recovery.basePrimarySequence).toBe('number');
    expect(recovery.logs[0].byteLength).toBe(18_446_744_073_709_551_615n);
    expect(recovery.logs[0].lastSequence).toBe(4_294_967_295);
    expect(recovery.logs[0].diagnosticCode).toBe('logHashMismatch');
    expect(recovery.diagnosticCodes).toEqual(['logHashMismatch']);
    expect(recovery.baseSha256).toBeUndefined();
    expect(recovery.logs[1].byteLength).toBeUndefined();
    expect(recovery.logs[1].format).toBeUndefined();
    expect(value.suggestion).toBe('Inspect the source logs');
  });

  it('returns no recovery report for unrelated errors', () => {
    expect(recoveryFailureDetails(undefined)).toBeUndefined();
    expect(recoveryFailureDetails({ code: 'sourceUnavailable', message: 'Unavailable' })).toBeUndefined();
  });

  it('rejects malformed recovery data at the boundary', () => {
    for (const value of [
      { ...report(), basePrimarySequence: 4_294_967_296n },
      { ...report(), appliedEntries: -1n },
      { ...report(), baseChecksumValid: 'true' },
      { ...report(), status: 'recovered' },
      { ...report(), diagnosticCodes: [123] },
      { ...report(), logs: [{ ...report().logs[0], slot: 'log3' }] },
      { ...report(), logs: [{ ...report().logs[0], status: 'unknown' }] },
      { ...report(), logs: [...report().logs, report().logs[0]] },
    ]) {
      expect(() => recoveryFailureDetails(error(value))).toThrow();
    }
  });
});
