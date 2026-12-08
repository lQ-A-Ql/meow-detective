import { create, fromBinary, toBinary, toJson } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { PluginRunRequestSchema } from '@/gen/proto/meow/analysis/v1/plugin_pb';
import { RunReferenceResponseSchema, RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import { protobufValue } from '@/lib/api/protobuf';
import { runReference } from '@/lib/api/structure-codec';

describe('plugin run protocol', () => {
  it('retains the complete capture and idempotency key through binary and ProtoJSON', () => {
    const request = create(PluginRunRequestSchema, {
      capture: {
        source: { caseId: 'case', sourceId: 'source', revision: 9_007_199_254_740_993n },
        acquisitionId: 'acquisition',
      },
      clientRequestKey: 'plugin-request',
    });
    const decoded = fromBinary(PluginRunRequestSchema, toBinary(PluginRunRequestSchema, request));
    expect(decoded.capture?.source?.revision).toBe(9_007_199_254_740_993n);
    expect(decoded.capture?.acquisitionId).toBe('acquisition');
    expect(decoded.clientRequestKey).toBe('plugin-request');
    expect(toJson(PluginRunRequestSchema, decoded)).toEqual({
      capture: {
        source: { caseId: 'case', sourceId: 'source', revision: '9007199254740993' },
        acquisitionId: 'acquisition',
      },
      clientRequestKey: 'plugin-request',
    });
  });

  it('uses the shared run response and preserves the admitted attempt', () => {
    const response = create(RunReferenceResponseSchema, {
      result: {
        case: 'value',
        value: { caseId: 'case', runId: 'run', attemptId: 'attempt', state: RunState.QUEUED },
      },
    });
    const decoded = fromBinary(RunReferenceResponseSchema, toBinary(RunReferenceResponseSchema, response));
    const reference = runReference(protobufValue(decoded.result));
    expect(reference).toMatchObject({
      caseId: 'case',
      runId: 'run',
      attemptId: 'attempt',
      state: 'queued',
    });
  });
});
