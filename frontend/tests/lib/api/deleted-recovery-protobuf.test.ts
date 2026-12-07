import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  DeletedFileRecoverySchema,
  ReadDeletedRecoveryRangeResponseSchema,
  RecoveryAllocationState,
  RecoveryCompleteness,
  RunDeletedRecoveryRequestSchema,
} from '@/gen/proto/meow/recovery/deleted/v1/deleted_pb';
import { decodeProto, encodeProto, protobufValue } from '@/lib/api/protobuf';
import { recoveryCandidate } from '@/lib/api/recovery-codec';

describe('deleted recovery protobuf', () => {
  it('preserves bytes and full uint64 offsets', () => {
    const offset = (1n << 64n) - 5n;
    const data = new Uint8Array([0, 255, 128, 65]);
    const encoded = encodeProto(ReadDeletedRecoveryRangeResponseSchema, {
      result: {
        case: 'value',
        value: {
          recoveryId: `recovery:${'a'.repeat(64)}`,
          offset,
          data,
          bytesRead: data.length,
          declaredSize: offset + BigInt(data.length),
          eof: true,
          verifiedRangeOrdinals: [0, 3],
        },
      },
    });
    const value = protobufValue(decodeProto(ReadDeletedRecoveryRangeResponseSchema, encoded).result);
    expect(value.offset).toBe(offset);
    expect(value.declaredSize).toBe((1n << 64n) - 1n);
    expect(value.data).toEqual(data);
    expect(value.verifiedRangeOrdinals).toEqual([0, 3]);
  });

  it('retains optional zero values and the selected case', () => {
    const encoded = encodeProto(RunDeletedRecoveryRequestSchema, {
      caseId: 'case-1',
      dataSourceId: 'source-1',
      partitionIndex: 0,
    });
    const request = decodeProto(RunDeletedRecoveryRequestSchema, encoded);
    expect(request.caseId).toBe('case-1');
    expect(request.partitionIndex).toBe(0);

    const record = create(DeletedFileRecoverySchema, {
      id: `recovery:${'a'.repeat(64)}`,
      dataSourceId: 'source-1',
      mode: 0,
      mftSequence: 0,
      deletedAtUnix: 0n,
      declaredSize: (1n << 64n) - 1n,
      completeness: RecoveryCompleteness.METADATA_ONLY,
      allocationState: RecoveryAllocationState.UNVERIFIED,
    });
    const candidate = recoveryCandidate(
      decodeProto(DeletedFileRecoverySchema, encodeProto(DeletedFileRecoverySchema, record)),
    );
    expect(candidate.mode).toBe(0);
    expect(candidate.mftSequence).toBe(0);
    expect(candidate.deletedAtUnix).toBe(0n);
    expect(candidate.declaredSize).toBe((1n << 64n) - 1n);
    expect(candidate.completeness).toBe('metadata_only');
    expect(candidate.allocationState).toBe('unverified');
    expect(candidate.filesystemUuid).toBeUndefined();
  });
});
