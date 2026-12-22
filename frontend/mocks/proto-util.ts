import {
  create,
  fromBinary,
  toBinary,
  type DescMessage,
  type MessageInitShape,
  type MessageShape,
} from '@bufbuild/protobuf';
import { ReceiptKind } from '@/gen/proto/meow/evidence/v1/reference_pb';
import type { EvidenceRefSchema, ReceiptRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import type { EvidenceBindingSchema } from '@/gen/proto/meow/evidence/v1/binding_pb';
import { ResultPublicationState } from '@/gen/proto/meow/common/v1/result_pb';
import type { ResultOriginSchema } from '@/gen/proto/meow/common/v1/result_pb';

export type MockHandler = (payload: Uint8Array) => ArrayBuffer | undefined;

export const MOCK_CASE_ID = 'case-mock-001';
export const MOCK_GENERATION = 'mock-gen-1';

export function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
}

export function encodeProto<Schema extends DescMessage>(schema: Schema, input: MessageInitShape<Schema>): ArrayBuffer {
  return toArrayBuffer(toBinary(schema, create(schema, input)));
}

type ValueOfResult<R> = R extends { case: 'value'; value?: infer V } ? V : never;

export function ok<Schema extends DescMessage>(
  schema: Schema,
  value: MessageInitShape<Schema> extends { result?: infer R } ? ValueOfResult<R> : never,
): ArrayBuffer {
  return encodeProto(schema, { result: { case: 'value', value } } as unknown as MessageInitShape<Schema>);
}

export function evTime(text: string) {
  return { text };
}

export function sourceRevision(sourceId: string, caseId = MOCK_CASE_ID) {
  return { caseId, sourceId, revision: 1n };
}

export function sourceCapture(sourceId: string, caseId = MOCK_CASE_ID) {
  return {
    source: sourceRevision(sourceId, caseId),
    acquisitionId: `acq-${sourceId}`,
  };
}

export function mockBinding(sourceId: string, caseId = MOCK_CASE_ID): MessageInitShape<typeof EvidenceBindingSchema> {
  return {
    capture: sourceCapture(sourceId, caseId),
    scopeFingerprint: new Uint8Array([1, 2, 3, 4]),
    generationIdentity: MOCK_GENERATION,
    dependencies: [sourceRevision(sourceId, caseId)],
  };
}

export function mockOrigin(): MessageInitShape<typeof ResultOriginSchema> {
  return {
    storageGeneration: MOCK_GENERATION,
    recordRevision: 1n,
    publication: ResultPublicationState.CONFIRMED,
  };
}

export function decode<Schema extends DescMessage>(
  schema: Schema,
  payload: Uint8Array | undefined,
): MessageShape<Schema> {
  return fromBinary(schema, payload instanceof Uint8Array ? payload : new Uint8Array());
}

export function fileRef(
  sourceId: string,
  fileEntryId: string,
  caseId = MOCK_CASE_ID,
): MessageInitShape<typeof EvidenceRefSchema> {
  return {
    target: {
      case: 'file',
      value: {
        fileEntryId,
        generation: {
          generation: MOCK_GENERATION,
          sourceRevision: { caseId, sourceId, revision: 1n },
        },
      },
    },
  };
}

export function artifactRef(
  sourceId: string,
  artifactId: string,
  caseId = MOCK_CASE_ID,
): MessageInitShape<typeof EvidenceRefSchema> {
  return {
    target: {
      case: 'artifact',
      value: {
        artifactId,
        generation: {
          generation: MOCK_GENERATION,
          sourceRevision: { caseId, sourceId, revision: 1n },
        },
      },
    },
  };
}

export function timelineRef(
  sourceId: string,
  timelineEventId: string,
  caseId = MOCK_CASE_ID,
): MessageInitShape<typeof EvidenceRefSchema> {
  return {
    target: {
      case: 'timeline',
      value: {
        timelineEventId,
        generation: {
          generation: MOCK_GENERATION,
          sourceRevision: { caseId, sourceId, revision: 1n },
        },
      },
    },
  };
}

export function receiptRef(
  sourceId: string,
  id: string,
  caseId = MOCK_CASE_ID,
): MessageInitShape<typeof ReceiptRefSchema> {
  return {
    kind: ReceiptKind.SNAPSHOT_ANALYSIS,
    id,
    generation: {
      generation: MOCK_GENERATION,
      sourceRevision: { caseId, sourceId, revision: 1n },
    },
  };
}

export function asBigInt(value: number | bigint | string | undefined): bigint {
  if (typeof value === 'bigint') return value;
  if (typeof value === 'number') return BigInt(Math.trunc(value));
  if (typeof value === 'string' && value.trim()) return BigInt(value);
  return 0n;
}
