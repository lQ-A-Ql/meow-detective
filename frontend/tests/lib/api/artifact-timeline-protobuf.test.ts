import { describe, expect, it } from 'vitest';
import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { GetArtifactByIdResponseSchema } from '@/gen/proto/meow/artifacts/v1/artifacts_pb';
import { GetTimelineFacetsResponseSchema } from '@/gen/proto/meow/timeline/facets/v1/facets_pb';
import {
  GetTimelineProjectionStatusResponseSchema,
  ProjectionState,
} from '@/gen/proto/meow/timeline/projection/v1/projection_pb';
import { attributeFields, displayCount } from '@/lib/api/attributes-codec';
import { protobufValue } from '@/lib/api/protobuf';
import { requireResultOrigin, requireResultReference } from '@/lib/api/result-reference';
import { ResultPublicationState } from '@/gen/proto/meow/common/v1/result_pb';

describe('artifact and timeline binary messages', () => {
  it('preserves large integer attributes and optional confidence', () => {
    const message = create(GetArtifactByIdResponseSchema, {
      result: {
        case: 'value',
        value: {
          id: 'ds:source:artifact',
          artifactType: 'LinuxJournal',
          confidence: 0,
          evidenceRef: {
            target: {
              case: 'artifact',
              value: {
                generation: {
                  sourceRevision: { caseId: 'case', sourceId: 'source', revision: 9007199254740993n },
                  generation: 'actual-result-input',
                },
                artifactId: 'artifact',
              },
            },
          },
          origin: {
            storageGeneration: 'source.fjall.build.analysis',
            recordRevision: 42n,
            publication: ResultPublicationState.UNCONFIRMED,
          },
          attrs: {
            counter: { value: { case: 'unsignedInteger', value: 18446744073709551615n } },
            nested: {
              value: {
                case: 'object',
                value: {
                  fields: { text: { value: { case: 'text', value: 'entry' } } },
                },
              },
            },
          },
        },
      },
    });
    const value = protobufValue(
      fromBinary(GetArtifactByIdResponseSchema, toBinary(GetArtifactByIdResponseSchema, message)).result,
    );
    expect(value.confidence).toBe(0);
    expect(value.extractorVersion).toBeUndefined();
    expect(requireResultReference(value.evidenceRef, 'artifact').target.case).toBe('artifact');
    expect(requireResultOrigin(value.origin).recordRevision).toBe(42n);
    expect(() => requireResultReference(value.evidenceRef, 'timeline')).toThrow();
    expect(() => requireResultOrigin(undefined)).toThrow();
    expect(attributeFields(value.attrs)).toEqual({
      counter: 18446744073709551615n,
      nested: { text: 'entry' },
    });
  });

  it('preserves facet count precision and rejects an unrepresentable display count', () => {
    const message = create(GetTimelineFacetsResponseSchema, {
      result: { case: 'value', value: { totalEvents: 9007199254740993n } },
    });
    const decoded = fromBinary(GetTimelineFacetsResponseSchema, toBinary(GetTimelineFacetsResponseSchema, message));
    expect(protobufValue(decoded.result).totalEvents).toBe(9007199254740993n);
    expect(() => displayCount(protobufValue(decoded.result).totalEvents)).toThrow(RangeError);
    expect(displayCount(42n)).toBe(42);
  });

  it('retains explicit zero resource bytes separately from absence', () => {
    const message = create(GetTimelineProjectionStatusResponseSchema, {
      result: {
        case: 'value',
        value: {
          state: ProjectionState.DEFERRED,
          sources: [{ dataSourceId: 'source', state: ProjectionState.DEFERRED, requiredBytes: 0n }],
        },
      },
    });
    const decoded = fromBinary(
      GetTimelineProjectionStatusResponseSchema,
      toBinary(GetTimelineProjectionStatusResponseSchema, message),
    );
    const source = protobufValue(decoded.result).sources[0];
    expect(source.requiredBytes).toBe(0n);
    expect(source.availableBytes).toBeUndefined();
  });
});
