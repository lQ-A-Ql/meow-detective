import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  HiveSessionSchema,
  RecoveryStatus,
  LogSlot,
  LogStatus,
  LogFormat,
  RecoverySchema,
} from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import { hiveSession } from '@/lib/api/registry-browser-codec';
import { encodeProto, decodeProto } from '@/lib/api/protobuf';
import { registryWireSession } from '../../fixtures/registry-browser';

describe('registry recovery provenance', () => {
  it('preserves log lengths and explicit absence through binary messages', () => {
    const message = registryWireSession();
    message.recovery = create(RecoverySchema, {
      status: RecoveryStatus.RECOVERED,
      resultSha256: 'ab'.repeat(32),
      logs: [
        {
          slot: LogSlot.LOG1,
          status: LogStatus.APPLIED,
          byteLength: 18_446_744_073_709_551_615n,
          format: LogFormat.HVLE,
        },
        { slot: LogSlot.LOG2, status: LogStatus.MISSING },
      ],
    });
    const bytes = encodeProto(HiveSessionSchema, message);
    const session = hiveSession(decodeProto(HiveSessionSchema, bytes));
    expect(session.recovery?.status).toBe('recovered');
    expect(session.recovery?.logs[0].byteLength).toBe(18_446_744_073_709_551_615n);
    expect(session.recovery?.logs[1].byteLength).toBeUndefined();
  });

  it('rejects unknown recovery and log enums', () => {
    for (const recovery of [
      { status: 999 as RecoveryStatus },
      { status: RecoveryStatus.FAILED, logs: [{ slot: 999 as LogSlot, status: LogStatus.INVALID }] },
      { status: RecoveryStatus.FAILED, logs: [{ slot: LogSlot.LOG1, status: 999 as LogStatus }] },
      {
        status: RecoveryStatus.FAILED,
        logs: [{ slot: LogSlot.LOG1, status: LogStatus.INVALID, format: 999 as LogFormat }],
      },
    ]) {
      const input = registryWireSession();
      input.recovery = create(RecoverySchema, recovery);
      const message = decodeProto(HiveSessionSchema, encodeProto(HiveSessionSchema, input));
      expect(() => hiveSession(message)).toThrow();
    }
  });
});
