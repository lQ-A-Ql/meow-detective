import { describe, expect, it } from 'vitest';
import { derivedBootPolicy } from '@/features/emulation/derived-boot-policy';
import { create } from '@bufbuild/protobuf';
import { BootRoute, PreflightSchema } from '@/gen/proto/meow/emulation/v1/emulation_pb';

const direct = create(PreflightSchema, {
  dataSourceId: 'source-1',
  installs: [],
  recommendedBootRoute: BootRoute.RECOVERY_MEDIA,
  directVolume: {
    bytesPerSector: 512,
    logicalMediaBytes: 2_000_396_321_280n,
    declaredVolumeBytes: 275_402_194_432n,
    verifiedExtentBytes: 275_402_194_944n,
    volumeSerial: '4482D035A65A1162',
  },
});

describe('derived boot policy', () => {
  it('requires recovery media for a direct volume and admits a verified selection', () => {
    expect(derivedBootPolicy(direct, false).allowed).toBe(false);
    expect(derivedBootPolicy(direct, true).allowed).toBe(true);
    expect(derivedBootPolicy({ ...direct, directVolume: undefined }, false).allowed).toBe(true);
  });
  it('rejects unverified backup and unsupported 4K/MBR capacity', () => {
    const volume = direct.directVolume!;
    for (const change of [
      { verifiedExtentBytes: undefined },
      { bytesPerSector: 4096 },
      { verifiedExtentBytes: 0xffff_ffffn * 512n },
    ]) {
      expect(derivedBootPolicy({ ...direct, directVolume: { ...volume, ...change } }, true).allowed).toBe(false);
    }
  });
});
