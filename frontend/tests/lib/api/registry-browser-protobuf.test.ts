import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import {
  CoverageStatus,
  HiveReadState,
  HiveView,
  ItemReadState,
  OverlaySource,
  ValueDecodeStatus,
  ListHivesRequestSchema,
  ListHivesResponseSchema,
  OpenHiveResponseSchema,
  ReadValueRangeResponseSchema,
  OpenHiveRequestSchema,
  SearchHiveResponseSchema,
  HiveDescriptorSchema,
  KeyMetadataSchema,
} from '@/gen/proto/meow/registry/browser/v1/browser_pb';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { decodeProto, encodeProto, protobufValue } from '@/lib/api/protobuf';
import { hive, hivePage, hiveSession, key, valueRange, searchPage } from '@/lib/api/registry-browser-codec';
import { registrySessionMatches } from '@/features/registry-browser/session-reference';

const source = { caseId: 'case', sourceId: 'source', revision: 18_446_744_073_709_551_615n };
const fileRef = create(EvidenceRefSchema, {
  target: { case: 'file', value: { fileEntryId: '42', generation: { sourceRevision: source, generation: 'catalog' } } },
});

describe('registry browser binary messages', () => {
  it('keeps the complete source revision and independent input fingerprint', () => {
    const request = decodeProto(
      ListHivesRequestSchema,
      encodeProto(ListHivesRequestSchema, { caseId: 'case', source, limit: 10 }),
    );
    expect(request.source?.revision).toBe(source.revision);
    const response = decodeProto(
      ListHivesResponseSchema,
      encodeProto(ListHivesResponseSchema, {
        result: {
          case: 'value',
          value: {
            sourceRevision: source,
            inputFingerprint: 'catalog-input',
            hives: [{ fileRef, byteLength: source.revision, readState: HiveReadState.READABLE }],
            coverage: { declaredCount: source.revision, status: CoverageStatus.COMPLETE },
            diagnostics: [{ code: 'partialHive', recoverable: true }],
          },
        },
      }),
    );
    const page = hivePage(protobufValue(response.result));
    expect(page.sourceRevision.revision).toBe(source.revision);
    expect(page.inputFingerprint).toBe('catalog-input');
    expect(page.hives[0].fileRef).toEqual(fileRef);
    expect(page.hives[0].byteLength).toBe(source.revision);
    expect(page.coverage.declaredCount).toBe(source.revision);
    expect(page.diagnostics[0].$typeName).toBe('meow.registry.browser.v1.Diagnostic');
  });

  it('requires the session and descriptor to retain the opened file reference', () => {
    const input = decodeProto(
      OpenHiveRequestSchema,
      encodeProto(OpenHiveRequestSchema, { caseId: 'case', fileRef, view: HiveView.BASE }),
    );
    expect(input.fileRef).toEqual(fileRef);
    const response = decodeProto(
      OpenHiveResponseSchema,
      encodeProto(OpenHiveResponseSchema, {
        result: {
          case: 'value',
          value: {
            fileRef,
            sessionId: 'session',
            source: {
              caseId: 'case',
              dataSourceId: 'source',
              fileId: 'ds:source:42',
              sourceRevision: source,
              inputFingerprint: 'file-input',
              view: HiveView.BASE,
            },
            hive: { fileRef, readState: HiveReadState.READABLE },
            rootKey: { readState: ItemReadState.READABLE, overlaySource: OverlaySource.BASE },
          },
        },
      }),
    );
    const session = hiveSession(protobufValue(response.result));
    const context = {
      caseId: 'case',
      dataSourceId: 'source',
      sourceRevision: session.source.sourceRevision,
      catalogGeneration: 'catalog',
    };
    expect(registrySessionMatches(session, fileRef, context, 'base')).toBe(true);
    const changed = create(EvidenceRefSchema, {
      target: {
        case: 'file',
        value: {
          fileEntryId: '42',
          generation: { sourceRevision: { ...source, sourceId: 'other-source' }, generation: 'catalog' },
        },
      },
    });
    expect(registrySessionMatches({ ...session, fileRef: changed }, fileRef, context, 'base')).toBe(false);
    const wrongGeneration = create(EvidenceRefSchema, {
      target: {
        case: 'file',
        value: {
          fileEntryId: '42',
          generation: { sourceRevision: source, generation: 'catalog-replaced' },
        },
      },
    });
    expect(
      registrySessionMatches(
        { ...session, hive: { ...session.hive, fileRef: wrongGeneration } },
        fileRef,
        context,
        'base',
      ),
    ).toBe(false);
  });

  it('keeps value ranges binary and all uint64 fields as bigint', () => {
    const response = decodeProto(
      ReadValueRangeResponseSchema,
      encodeProto(ReadValueRangeResponseSchema, {
        result: {
          case: 'value',
          value: {
            valueId: 'value',
            offset: source.revision - 1n,
            totalLength: source.revision,
            bytes: new Uint8Array([0, 255]),
            decodeStatus: ValueDecodeStatus.RAW_ONLY,
            overlaySource: OverlaySource.BASE,
          },
        },
      }),
    );
    const range = valueRange(protobufValue(response.result));
    expect(range.offset).toBe(source.revision - 1n);
    expect(range.totalLength).toBe(source.revision);
    expect(range.bytes).toEqual(new Uint8Array([0, 255]));
    const search = decodeProto(
      SearchHiveResponseSchema,
      encodeProto(SearchHiveResponseSchema, {
        result: {
          case: 'value',
          value: {
            totalMatches: source.revision,
            hits: [
              {
                dataOffset: source.revision,
                overlaySource: OverlaySource.BASE,
                dataOverlaySource: OverlaySource.BASE,
              },
            ],
          },
        },
      }),
    );
    const page = searchPage(protobufValue(search.result));
    expect(page.totalMatches).toBe(source.revision);
    expect(page.hits[0].dataOffset).toBe(source.revision);
  });

  it('rejects unknown enum values and missing file references', () => {
    for (const readState of [HiveReadState.UNSPECIFIED, 987 as HiveReadState]) {
      expect(() => hive(create(HiveDescriptorSchema, { fileRef, readState }))).toThrow();
    }
    expect(() =>
      key(create(KeyMetadataSchema, { readState: 987 as ItemReadState, overlaySource: OverlaySource.BASE })),
    ).toThrow();
    expect(() => hive(create(HiveDescriptorSchema, { readState: HiveReadState.READABLE }))).toThrow('reference');
  });
});
