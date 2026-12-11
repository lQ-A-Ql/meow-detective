import { create } from '@bufbuild/protobuf';
import type { RegistryBrowserClient } from '@/lib/api/registry-browser';
import type { RegistryKeyMetadata, RegistryValueMetadata } from '@/types/registryBrowser';
import { DiagnosticSchema } from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import { sameFileReference } from '@/lib/evidence-reference';
import { REGISTRY_BROWSER_LAYOUT } from '@/design/registry-browser';
import fixture from './data.json';
import type { RegistryHiveView } from '@/types/registryBrowser';
import { hives, inputFingerprint, keys, recovery, registryFileRef, sourceRevision, values } from './fixtures';

export type RegistryPreviewScenario = 'standard' | 'emptySource' | 'failedSource';
type MockKey = (typeof keys)[number];
type MockValue = (typeof values)[number];
const roots = fixture.roots as Record<string, string>;

function failure(code: string) {
  return Object.assign(new Error(code), { code });
}
function keyMetadata({ hive: _hive, children: _children, ...metadata }: MockKey): RegistryKeyMetadata {
  return metadata;
}
function valueMetadata({ keyId: _keyId, payload: _payload, ...metadata }: MockValue): RegistryValueMetadata {
  return metadata;
}
function page<T>(items: T[], cursor: string | undefined, limit: number, declared = items.length) {
  const offset = cursor ? Number(cursor) : 0;
  if (!Number.isSafeInteger(offset) || offset < 0 || !Number.isInteger(limit) || limit < 1 || limit > 100)
    throw failure('invalidRequest');
  const rows = items.slice(offset, offset + limit);
  return {
    rows,
    nextCursor: offset + rows.length < items.length ? String(offset + rows.length) : undefined,
    coverage: {
      declaredCount: BigInt(declared),
      returnedCount: rows.length,
      skippedCount: declared - items.length,
      status: declared === items.length ? ('complete' as const) : ('partial' as const),
    },
  };
}
function payloadRange(value: MockValue, offset: number, length: number) {
  const end = Math.min(Number(value.byteLength), offset + length);
  if (value.payload.kind === 'pattern')
    return Array.from({ length: Math.max(0, end - offset) }, (_, index) => (offset + index) % 256);
  const bytes =
    value.payload.kind === 'utf16'
      ? ((value.payload.text ?? '') + '\0').split('').flatMap((character) => {
          const code = character.charCodeAt(0);
          return [code & 255, code >> 8];
        })
      : ((value.payload.hex ?? '').match(/../g)?.map((pair) => parseInt(pair, 16)) ?? []);
  if (BigInt(bytes.length) !== value.byteLength) throw failure('invalidFixture');
  return bytes.slice(offset, end);
}

export function createRegistryBrowserMock(
  scenario: RegistryPreviewScenario = 'standard',
  delayMs = 0,
): RegistryBrowserClient {
  const sessions = new Map<string, { fileId: string; hive: string; view: RegistryHiveView }>();
  let sequence = 0;
  const pause = () => new Promise<void>((resolve) => setTimeout(resolve, delayMs));
  const owned = (sessionId: string, keyId: string) => {
    const session = sessions.get(sessionId);
    const key = keys.find((item) => item.keyId === keyId && item.hive === session?.hive);
    if (!session || !key) throw failure('expiredSession');
    if (key.readState === 'corrupt') throw failure('corruptKey');
    return key;
  };
  return {
    async listHives(request) {
      await pause();
      if (scenario === 'failedSource') throw failure('sourceUnavailable');
      const result = page(scenario === 'emptySource' ? [] : hives, request.cursor, request.limit);
      return {
        sourceRevision,
        inputFingerprint,
        hives: result.rows,
        coverage: result.coverage,
        nextCursor: result.nextCursor,
        diagnostics: [],
      };
    },
    async openHive(request) {
      await pause();
      if (request.caseId !== fixture.caseId) throw failure('invalidRequest');
      const hive = hives.find((item) => sameFileReference(item.fileRef, request.fileRef));
      if (!hive || !['base', 'recovered'].includes(request.view)) throw failure('invalidRequest');
      if (hive.readState === 'locked') throw failure('lockedHive');
      const name = hive.fileId.split(':').slice(-1)[0];
      const root = keys.find((key) => key.keyId === roots[name])!;
      const sessionId = `synthetic-session-${++sequence}`;
      sessions.set(sessionId, { fileId: hive.fileId, hive: name, view: request.view });
      return {
        fileRef: registryFileRef(hive.fileId),
        sessionId,
        source: {
          caseId: fixture.caseId,
          dataSourceId: hive.dataSourceId,
          fileId: hive.fileId,
          sourceRevision,
          inputFingerprint,
          view: request.view,
        },
        hive,
        rootKey: keyMetadata(root),
        expiresAt: '2099-01-01T00:00:00Z',
        diagnostics:
          hive.name === 'SOFTWARE' && request.view === 'base'
            ? [create(DiagnosticSchema, { code: 'transactionLogsNotMerged', recoverable: false, itemId: hive.fileId })]
            : [],
        recovery:
          request.view === 'recovered'
            ? {
                ...recovery,
                status: hive.name === 'SOFTWARE' ? 'recovered' : 'notNeeded',
              }
            : undefined,
      };
    },
    async resolveKey(request) {
      await pause();
      const session = sessions.get(request.sessionId);
      const key = keys.find(
        (item) => item.hive === session?.hive && item.path.toLowerCase() === request.keyPath.toLowerCase(),
      );
      if (!key) throw failure('keyNotFound');
      return keyMetadata(owned(request.sessionId, key.keyId));
    },
    async listSubkeys(request) {
      await pause();
      const parent = owned(request.sessionId, request.keyId);
      const children = parent.children.map((id) => keyMetadata(keys.find((item) => item.keyId === id)!));
      const result = page(children, request.cursor, request.limit);
      return { keys: result.rows, coverage: result.coverage, nextCursor: result.nextCursor, diagnostics: [] };
    },
    async listValues(request) {
      await pause();
      const parent = owned(request.sessionId, request.keyId);
      const rows = values.filter((item) => item.keyId === parent.keyId).map(valueMetadata);
      const result = page(rows, request.cursor, request.limit, parent.valueCount);
      return {
        values: result.rows,
        coverage: result.coverage,
        nextCursor: result.nextCursor,
        diagnostics:
          result.coverage.status === 'partial'
            ? [create(DiagnosticSchema, { code: 'partialValues', recoverable: false })]
            : [],
      };
    },
    async readValueRange(request) {
      await pause();
      owned(request.sessionId, request.keyId);
      const value = values.find((item) => item.keyId === request.keyId && item.valueId === request.valueId);
      if (
        !value ||
        request.offset < 0n ||
        request.offset > BigInt(Number.MAX_SAFE_INTEGER) ||
        !Number.isInteger(request.length) ||
        request.length < 1 ||
        request.length > REGISTRY_BROWSER_LAYOUT.valueRangeBytes
      )
        throw failure('invalidRequest');
      const bytes = Uint8Array.from(payloadRange(value, Number(request.offset), request.length));
      return {
        valueId: value.valueId,
        offset: request.offset,
        totalLength: value.byteLength,
        bytes,
        eof: request.offset + BigInt(bytes.length) >= value.byteLength,
        decodeStatus: value.payload.text !== undefined ? 'decoded' : 'rawOnly',
        decodedText: value.payload.text,
        diagnostics: [],
        overlaySource: value.dataOverlaySource,
      };
    },
    async searchHive() {
      throw failure('unsupported');
    },
    async locateSearchHit() {
      throw failure('unsupported');
    },
    async closeHive(request) {
      sessions.delete(request.sessionId);
      return true;
    },
  };
}
