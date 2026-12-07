import { create } from '@bufbuild/protobuf';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import {
  HiveSessionSchema,
  HiveReadState,
  HiveView,
  ItemReadState,
  OverlaySource,
} from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import { hiveSession } from '@/lib/api/registry-browser-codec';

export function registryFileReference(sourceId = 'source', generation = 'catalog', revision = 7n) {
  return create(EvidenceRefSchema, {
    target: {
      case: 'file',
      value: {
        fileEntryId: '42',
        generation: { generation, sourceRevision: { caseId: 'case', sourceId, revision } },
      },
    },
  });
}

export function registryWireSession() {
  const fileRef = registryFileReference();
  return create(HiveSessionSchema, {
    fileRef,
    sessionId: 'session',
    expiresAt: '2026-12-07T12:00:00Z',
    source: {
      caseId: 'case',
      dataSourceId: 'source',
      fileId: 'ds:source:42',
      sourceRevision: { caseId: 'case', sourceId: 'source', revision: 7n },
      inputFingerprint: 'input-fingerprint',
      view: HiveView.BASE,
    },
    hive: {
      fileRef,
      fileId: 'ds:source:42',
      dataSourceId: 'source',
      name: 'SOFTWARE',
      evidencePath: 'Windows/System32/config/SOFTWARE',
      byteLength: 8192n,
      readState: HiveReadState.READABLE,
    },
    rootKey: {
      keyId: 'root',
      name: 'ROOT',
      subkeyCount: 1,
      valueCount: 1,
      readState: ItemReadState.READABLE,
      overlaySource: OverlaySource.BASE,
    },
  });
}

export function registrySession() {
  return hiveSession(registryWireSession());
}
