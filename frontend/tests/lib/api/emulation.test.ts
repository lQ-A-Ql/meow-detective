import { describe, expect, it } from 'vitest';
import { encodeProto, decodeProto, protobufValue } from '@/lib/api/protobuf';
import {
  PrepareRequestSchema,
  SessionRequestSchema,
  PreflightResponseSchema,
  FsRepairResponseSchema,
  NetworkMode,
  BootRoute,
  FsVolumeState,
} from '@/gen/proto/meow/emulation/v1/emulation_pb';

describe('emulation binary messages', () => {
  it('retains the originating case, explicit options and boot authorization', () => {
    const request = decodeProto(
      PrepareRequestSchema,
      encodeProto(PrepareRequestSchema, {
        caseId: 'case-a',
        dataSourceId: 'source',
        allowDirectBoot: true,
        options: { networkMode: NetworkMode.OFF, processorCount: 4, memoryMib: 8192 },
      }),
    );
    expect(request.caseId).toBe('case-a');
    expect(request.allowDirectBoot).toBe(true);
    expect(request.options?.networkMode).toBe(NetworkMode.OFF);
    const session = decodeProto(
      SessionRequestSchema,
      encodeProto(SessionRequestSchema, {
        caseId: request.caseId,
        sessionId: 'emulation-1',
      }),
    );
    expect(session.caseId).toBe('case-a');
  });
  it('preserves media revisions and NTFS geometry beyond Number precision', () => {
    const response = decodeProto(
      PreflightResponseSchema,
      encodeProto(PreflightResponseSchema, {
        result: {
          case: 'value',
          value: {
            recommendedBootRoute: BootRoute.RECOVERY_MEDIA,
            mediaPlan: {
              media: [{ sourceRevision: 18_446_744_073_709_551_615n, logicalBytes: 9_007_199_254_740_993n }],
            },
            directVolume: { bytesPerSector: 512, declaredVolumeBytes: 9_007_199_254_740_993n },
          },
        },
      }),
    );
    const value = protobufValue(response.result);
    expect(value.mediaPlan?.media[0].sourceRevision).toBe(18_446_744_073_709_551_615n);
    expect(value.directVolume?.declaredVolumeBytes).toBe(9_007_199_254_740_993n);
  });
  it('preserves exact repair length and both assessed states', () => {
    const response = decodeProto(
      FsRepairResponseSchema,
      encodeProto(FsRepairResponseSchema, {
        result: {
          case: 'value',
          value: {
            items: [
              {
                initialState: FsVolumeState.DIRTY,
                state: FsVolumeState.CLEAN,
                repaired: true,
                logBytes: 9_007_199_254_740_993n,
              },
            ],
          },
        },
      }),
    );
    const item = protobufValue(response.result).items[0];
    expect(item.logBytes).toBe(9_007_199_254_740_993n);
    expect(item.initialState).toBe(FsVolumeState.DIRTY);
    expect(item.state).toBe(FsVolumeState.CLEAN);
  });
});
