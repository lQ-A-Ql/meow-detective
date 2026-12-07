import { describe, expect, it } from 'vitest';
import { encodeProto, decodeProto, protobufValue } from '@/lib/api/protobuf';
import {
  MountImageRequestSchema,
  MountResponseSchema,
  MountState,
  MountMode,
} from '@/gen/proto/meow/mount/v1/mount_pb';

describe('mount binary messages', () => {
  it('preserves the case and explicit partition in the raw request', () => {
    const request = decodeProto(
      MountImageRequestSchema,
      encodeProto(MountImageRequestSchema, {
        caseId: 'case-a',
        dataSourceId: 'source',
        partitionIndex: 3,
        mountPoint: 'M:',
      }),
    );
    expect(request.caseId).toBe('case-a');
    expect(request.partitionIndex).toBe(3);
    expect(request.mountPoint).toBe('M:');
  });
  it('retains all bits of handle counts and the physical mode', () => {
    const response = decodeProto(
      MountResponseSchema,
      encodeProto(MountResponseSchema, {
        result: {
          case: 'value',
          value: {
            target: { mountId: 'physical-1', dataSourceId: 'source', mode: MountMode.PHYSICAL_DISK, readOnly: true },
            state: MountState.MOUNTED,
            activeHandleCount: 18_446_744_073_709_551_615n,
          },
        },
      }),
    );
    const status = protobufValue(response.result);
    expect(status.activeHandleCount).toBe(18_446_744_073_709_551_615n);
    expect(status.target?.mode).toBe(MountMode.PHYSICAL_DISK);
  });
});
