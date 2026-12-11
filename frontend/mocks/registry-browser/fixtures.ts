import { create } from '@bufbuild/protobuf';
import { SourceRevisionRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import {
  HiveDescriptorSchema,
  HiveReadState,
  ItemReadState,
  KeyMetadataSchema,
  OverlaySource,
  ValueMetadataSchema,
} from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import { hive, key, valueMetadata } from '@/lib/api/registry-browser-codec';
import type { RegistryRecovery } from '@/types/registryBrowser';
import fixture from './data.json';
import recoveryContract from './recovery-contract.json';

export const sourceRevision = create(SourceRevisionRefSchema, {
  caseId: fixture.caseId,
  sourceId: fixture.dataSourceId,
  revision: 1n,
});
export const inputFingerprint = 'synthetic-registry-input';

const hiveStates: Record<string, HiveReadState> = {
  readable: HiveReadState.READABLE,
  locked: HiveReadState.LOCKED,
};
const itemStates: Record<string, ItemReadState> = {
  readable: ItemReadState.READABLE,
  deferred: ItemReadState.DEFERRED,
  unsupported: ItemReadState.UNSUPPORTED,
  corrupt: ItemReadState.CORRUPT,
};

export function registryFileRef(fileId: string) {
  const prefix = `ds:${sourceRevision.sourceId}:`;
  if (!fileId.startsWith(prefix)) throw new Error('Invalid registry fixture file identity');
  return create(EvidenceRefSchema, {
    target: {
      case: 'file',
      value: {
        fileEntryId: fileId.slice(prefix.length),
        generation: { generation: 'synthetic-catalog', sourceRevision },
      },
    },
  });
}

export const hives = fixture.hives.map((item) =>
  hive(
    create(HiveDescriptorSchema, {
      ...item,
      fileRef: registryFileRef(item.fileId),
      byteLength: BigInt(item.byteLength),
      readState: hiveStates[item.readState],
    }),
  ),
);

export const keys = fixture.keys.map((item) => ({
  ...key(
    create(KeyMetadataSchema, { ...item, readState: itemStates[item.readState], overlaySource: OverlaySource.BASE }),
  ),
  hive: item.hive,
  children: item.children,
}));

export const values = fixture.values.map((item) => ({
  ...valueMetadata(
    create(ValueMetadataSchema, {
      ...item,
      byteLength: BigInt(item.byteLength),
      readState: itemStates[item.readState],
      overlaySource: OverlaySource.BASE,
      dataOverlaySource: OverlaySource.BASE,
    }),
  ),
  keyId: item.keyId,
  payload: item.payload,
}));

export const recovery: RegistryRecovery = {
  ...recoveryContract,
  status: 'recovered',
  logs: recoveryContract.logs.map((item, index) => ({
    ...item,
    slot: index === 0 ? 'log1' : 'log2',
    status: 'applied',
    format: 'hvle',
    byteLength: BigInt(item.byteLength),
  })),
};
