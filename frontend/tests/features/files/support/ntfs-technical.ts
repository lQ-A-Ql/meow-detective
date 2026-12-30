import type { NtfsTechnicalFile } from '@/types/files';
import { create } from '@bufbuild/protobuf';
import { TechnicalFileSchema } from '@/gen/proto/meow/preview/ntfs/v1/ntfs_pb';

export function ntfsTechnicalFile(runCount = 1): NtfsTechnicalFile {
  return create(TechnicalFileSchema, {
    inode: 42n,
    sequenceNumber: 1,
    flags: 1,
    recordOffset: 1024n,
    recordSize: 1024,
    recordRaw: new Uint8Array(),
    recordDecoded: new Uint8Array(),
    sourceRanges: [],
    attributes: [
      {
        recordOffset: 64,
        attributeType: 128,
        instance: 0,
        nonResident: true,
        raw: new Uint8Array(),
        dataRuns: Array.from({ length: runCount }, (_, index) => ({
          header: 0x11,
          lengthFieldSize: 1,
          offsetFieldSize: 1,
          clusterCount: 1n,
          logicalOffset: BigInt(index * 4096),
          absoluteLcn: BigInt(index + 2),
          raw: new Uint8Array([0x11, 1, 2]),
        })),
      },
    ],
    alternateStreams: [],
  });
}
