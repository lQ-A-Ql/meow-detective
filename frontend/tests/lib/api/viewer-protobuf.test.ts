import { describe, expect, it } from 'vitest';
import { create } from '@bufbuild/protobuf';
import {
  FilePreviewKind,
  OpenFileHandleRequestSchema,
  OpenFileHandleResponseSchema,
  ReadFileRangeRequestSchema,
  ReadFileRangeResponseSchema,
  CloseFileHandleRequestSchema,
  CloseFileHandleResponseSchema,
} from '@/gen/proto/meow/viewer/v1/viewer_pb';
import { ErrorCategory } from '@/gen/proto/meow/common/v1/error_pb';
import { EvidenceBindingSchema } from '@/gen/proto/meow/evidence/v1/binding_pb';
import { decodeProto, encodeProto, protobufValue } from '@/lib/api/protobuf';
import { jsonByteOffset } from '@/lib/byte-offset';
import { fileReferenceMessage } from '../../support/file-reference-message';

describe('Viewer Protobuf codec', () => {
  it('preserves binding messages and uint64 precision', () => {
    const size = 9007199254740993n;
    const source = { caseId: 'case-1', sourceId: 'source-1', revision: 7n };
    const binding = create(EvidenceBindingSchema, {
      capture: { source, acquisitionId: 'capture-1' },
      scopeFingerprint: Uint8Array.from({ length: 32 }, (_, index) => index),
      generationIdentity: 'generation-1',
      dependencies: [source],
    });
    const request = {
      fileRef: fileReferenceMessage('file-1', 'case-1', 'source-1', 7n),
      expectedSessionBinding: binding,
    };
    expect(decodeProto(OpenFileHandleRequestSchema, encodeProto(OpenFileHandleRequestSchema, request))).toEqual(
      create(OpenFileHandleRequestSchema, request),
    );
    const encoded = encodeProto(OpenFileHandleResponseSchema, {
      result: { case: 'value', value: { handleId: 'handle-1', size, previewKind: FilePreviewKind.IMAGE, binding } },
    });
    const handle = protobufValue(decodeProto(OpenFileHandleResponseSchema, encoded).result);
    expect(handle.size).toBe(size);
    expect(handle.binding).toEqual(binding);
  });

  it('keeps range offsets exact and exposes Uint8Array bytes', () => {
    const offset = 9007199254740993n;
    const data = new Uint8Array([0, 127, 255]);
    const request = encodeProto(ReadFileRangeRequestSchema, { handleId: 'handle-1', offset, length: 3 });
    expect(decodeProto(ReadFileRangeRequestSchema, request).offset).toBe(offset);
    const encoded = encodeProto(ReadFileRangeResponseSchema, {
      result: {
        case: 'value',
        value: { offset, data, eof: true, sourceRevision: { caseId: 'c', sourceId: 's', revision: 8n } },
      },
    });
    const range = protobufValue(decodeProto(ReadFileRangeResponseSchema, encoded).result);
    expect(range.offset).toBe(offset);
    expect(range.data).toEqual(data);
    expect(range.data).toBeInstanceOf(Uint8Array);
    expect(range.sourceRevision?.revision).toBe(8n);
  });

  it('encodes close requests and decodes their result', () => {
    const request = encodeProto(CloseFileHandleRequestSchema, { handleId: 'handle-1' });
    expect(decodeProto(CloseFileHandleRequestSchema, request).handleId).toBe('handle-1');
    const output = encodeProto(CloseFileHandleResponseSchema, { result: { case: 'value', value: { closed: true } } });
    expect(protobufValue(decodeProto(CloseFileHandleResponseSchema, output).result).closed).toBe(true);
  });

  it('preserves typed errors and rejects an absent result', () => {
    const output = encodeProto(ReadFileRangeResponseSchema, {
      result: {
        case: 'error',
        value: {
          code: 'EVIDENCE_BINDING_CHANGED',
          message: 'Changed evidence',
          category: ErrorCategory.VALIDATION,
          retryable: false,
        },
      },
    });
    let received: unknown;
    try {
      protobufValue(decodeProto(ReadFileRangeResponseSchema, output).result);
    } catch (error) {
      received = error;
    }
    expect(received).toEqual({
      code: 'EVIDENCE_BINDING_CHANGED',
      message: 'Changed evidence',
      category: 'validation',
      recoverable: false,
    });
    expect(() => protobufValue(decodeProto(ReadFileRangeResponseSchema, new Uint8Array()).result)).toThrow();
  });

  it('validates integers received at the remaining JSON control boundary', () => {
    expect(jsonByteOffset(Number.MAX_SAFE_INTEGER)).toBe(9007199254740991n);
    expect(() => jsonByteOffset(Number.MAX_SAFE_INTEGER + 1)).toThrow(RangeError);
    expect(() => jsonByteOffset(-1)).toThrow(RangeError);
    expect(() => jsonByteOffset(0.5)).toThrow(RangeError);
  });
});
