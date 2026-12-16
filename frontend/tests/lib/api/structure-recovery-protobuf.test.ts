import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { RunSummarySchema } from '@/gen/proto/meow/structure/query/v1/query_pb';
import { RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import { summary } from '@/lib/api/structure-codec';

describe('saved run recovery summary wire contract', () => {
  it('preserves the original run identity and optional typed recovery failure through generated binary messages', () => {
    const input = create(RunSummarySchema, {
      reference: { caseId: 'case-a', runId: 'original-run', attemptId: 'original-attempt', state: RunState.SUCCEEDED },
      attemptNumber: 3,
      eventSequence: 9007199254740993n,
      queryVersion: 'recovery-v2',
      canCancel: false,
      recoveryFailure: {
        stage: 'publication',
        code: 'saved_output_unavailable',
        message: 'Saved import output is unavailable.',
        retryable: true,
      },
    });
    const result = summary(fromBinary(RunSummarySchema, toBinary(RunSummarySchema, input)));
    expect(result.canCancel).toBe(false);
    expect(result.caseId).toBe('case-a');
    expect(result.runId).toBe('original-run');
    expect(result.attemptId).toBe('original-attempt');
    expect(result.eventSequence).toBe(9007199254740993n);
    expect(result.recoveryFailure).toEqual({
      stage: 'publication',
      code: 'saved_output_unavailable',
      message: 'Saved import output is unavailable.',
      retryable: true,
    });
  });

  it('preserves an explicit backend cancellation capability through the actual generated wire', () => {
    const input = create(RunSummarySchema, {
      reference: { caseId: 'case-a', runId: 'run', attemptId: 'attempt', state: RunState.INTERRUPTED },
      canCancel: true,
    });
    expect(summary(fromBinary(RunSummarySchema, toBinary(RunSummarySchema, input))).canCancel).toBe(true);
  });

  it('accepts a summary without a recovery failure', () => {
    const input = create(RunSummarySchema, {
      reference: { caseId: 'case-a', runId: 'run', attemptId: 'attempt', state: RunState.SUCCEEDED },
    });
    expect(summary(fromBinary(RunSummarySchema, toBinary(RunSummarySchema, input))).recoveryFailure).toBeUndefined();
  });

  it.each(['', 'unknown', 'Publication'])('rejects the unknown recovery stage %j', (stage) => {
    const input = create(RunSummarySchema, {
      reference: { caseId: 'case-a', runId: 'run', attemptId: 'attempt', state: RunState.SUCCEEDED },
      recoveryFailure: { stage, code: 'diagnostic', message: 'Unavailable', retryable: true },
    });
    expect(() => summary(input)).toThrow('Unknown run recovery stage');
  });

  it.each([
    { stage: 'preparation', code: '', message: 'Unavailable', retryable: true },
    { stage: 'publication', code: 'diagnostic', message: '', retryable: true },
  ])('rejects an incomplete recovery failure', (recoveryFailure) => {
    const input = create(RunSummarySchema, {
      reference: { caseId: 'case-a', runId: 'run', attemptId: 'attempt', state: RunState.SUCCEEDED },
      recoveryFailure,
    });
    expect(() => summary(input)).toThrow('Incomplete run recovery failure');
  });
});
