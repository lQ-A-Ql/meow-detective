import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  UpdateInfoResponseSchema,
  UpdatePhase,
  UpdateProgressSchema,
} from '@/gen/proto/meow/application/update/v1/update_pb';
import { protobufValue } from '@/lib/api/protobuf';
import { appUpdateProgress } from '@/lib/api/app-update-codec';
import { updateProgressPercent } from '@/features/app-update/progress';

describe('application update binary messages', () => {
  it('preserves release identity and an incompatible schema indicator', () => {
    const input = create(UpdateInfoResponseSchema, {
      result: {
        case: 'value',
        value: {
          currentVersion: '0.1.1',
          configured: true,
          portable: true,
          available: { version: '0.2.0', notes: 'release notes', schemaCompatible: false },
        },
      },
    });
    const decoded = fromBinary(UpdateInfoResponseSchema, toBinary(UpdateInfoResponseSchema, input));
    const info = protobufValue(decoded.result);
    expect(info.available?.version).toBe('0.2.0');
    expect(info.available?.schemaCompatible).toBe(false);
  });

  it('retains byte precision and derives only a bounded display percentage', () => {
    const maximum = (1n << 64n) - 1n;
    const input = create(UpdateProgressSchema, {
      phase: UpdatePhase.DOWNLOADING,
      downloadedBytes: maximum - 1n,
      totalBytes: maximum,
    });
    const decoded = fromBinary(UpdateProgressSchema, toBinary(UpdateProgressSchema, input));
    const progress = appUpdateProgress(decoded);
    expect(progress.totalBytes! - progress.downloadedBytes).toBe(1n);
    expect(updateProgressPercent(progress)).toBe(99.99);
    expect(updateProgressPercent({ ...progress, downloadedBytes: maximum })).toBe(100);
    expect(updateProgressPercent({ ...progress, totalBytes: undefined })).toBeUndefined();
  });

  it('rejects unknown phases and preserves the absence of a total', () => {
    for (const phase of [UpdatePhase.UNSPECIFIED, 999 as UpdatePhase]) {
      expect(() => appUpdateProgress(create(UpdateProgressSchema, { phase }))).toThrow('phase');
    }
    const progress = appUpdateProgress(create(UpdateProgressSchema, { phase: UpdatePhase.RESTARTING }));
    expect(progress.phase).toBe('restarting');
    expect(progress.totalBytes).toBeUndefined();
  });
});
