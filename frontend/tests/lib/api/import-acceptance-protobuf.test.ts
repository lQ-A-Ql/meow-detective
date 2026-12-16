import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { ImportDataSourceResponseSchema } from '@/gen/proto/meow/imports/v1/imports_pb';
import { RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import { importAcceptance } from '@/lib/api/import-codec';

function response() {
  return create(ImportDataSourceResponseSchema, {
    result: {
      case: 'value',
      value: { caseId: 'case-a', runId: 'original-run', attemptId: 'original-attempt', state: RunState.INTERRUPTED },
    },
    jobId: 'original-job',
    preparationFailure: {
      code: 'manifest_conflict',
      message: 'The import manifest conflicts with existing evidence; repair it and retry this run.',
      retryable: true,
    },
  });
}

describe('accepted import receipt', () => {
  it('retains the original run and job when preparation fails after acceptance', () => {
    const input = response();
    const accepted = importAcceptance(
      fromBinary(ImportDataSourceResponseSchema, toBinary(ImportDataSourceResponseSchema, input)),
    );
    expect(accepted).toMatchObject({
      caseId: 'case-a',
      runId: 'original-run',
      attemptId: 'original-attempt',
      state: 'interrupted',
      jobId: 'original-job',
      preparationFailure: {
        code: 'manifest_conflict',
        message: input.preparationFailure?.message,
        retryable: true,
      },
    });
  });

  it('does not invent a preparation failure for an accepted prepared import', () => {
    const input = response();
    input.preparationFailure = undefined;
    const accepted = importAcceptance(
      fromBinary(ImportDataSourceResponseSchema, toBinary(ImportDataSourceResponseSchema, input)),
    );
    expect(accepted.jobId).toBe('original-job');
    expect(accepted.preparationFailure).toBeUndefined();
  });

  it('rejects an incomplete accepted identity rather than losing the original job', () => {
    const input = response();
    input.jobId = '';
    expect(() => importAcceptance(input)).toThrow('Missing accepted import job identity');
  });
});
