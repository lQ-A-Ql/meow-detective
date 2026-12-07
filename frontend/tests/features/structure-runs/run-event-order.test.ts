import { describe, expect, it } from 'vitest';
import { mergeStructureRunSummary, StructureRunEventOrder } from '@/features/structure-runs/run-event-order';
import { create } from '@bufbuild/protobuf';
import { RunSummarySchema } from '@/gen/proto/meow/structure/query/v1/query_pb';
import { RunState } from '@/gen/proto/meow/structure/v1/run_pb';
import { summary as projectSummary } from '@/lib/api/structure-codec';
import type { StructureRunSummary } from '@/types/structureRun';
import type { StructureRunSignal } from '@/types/structureRunSignal';

const summary: StructureRunSummary = projectSummary(
  create(RunSummarySchema, {
    reference: { caseId: 'case', runId: 'run', attemptId: 'attempt-2', state: RunState.RUNNING },
    attemptNumber: 2,
    eventSequence: 9007199254740993n,
    queryVersion: 'snapshot-2',
    activityCount: 4n,
    targetCount: 2n,
  }),
);

const signal: StructureRunSignal = {
  $typeName: 'meow.events.lifecycle.v1.StructureRunChanged',
  caseId: 'case',
  runId: 'run',
  attemptId: 'attempt-2',
  attemptNumber: 2,
  sequence: 9007199254740994n,
  scope: { kind: 'activity', workKey: 'work', subjectId: 'target', targetId: 'target' },
};

describe('persisted structure event ordering', () => {
  it('preserves exact sequence order above JavaScript integer precision', () => {
    const order = new StructureRunEventOrder('case', 'run');
    order.snapshot(summary);
    expect(order.accept(signal)).toBe(true);
    expect(order.accept(signal)).toBe(false);
    expect(order.accept({ ...signal, sequence: BigInt(summary.eventSequence) })).toBe(false);
  });

  it('rejects old attempts, wrong bindings, and events older than the reconnect snapshot', () => {
    const order = new StructureRunEventOrder('case', 'run');
    order.snapshot({ ...summary, attemptId: 'attempt-3', attemptNumber: 3, eventSequence: 9007199254740996n });
    expect(order.accept(signal)).toBe(false);
    expect(order.accept({ ...signal, caseId: 'foreign', sequence: 9007199254740998n })).toBe(false);
    expect(order.accept({ ...signal, runId: 'foreign', sequence: 9007199254740998n })).toBe(false);
    expect(order.accept({ ...signal, sequence: 9007199254740998n })).toBe(false);
    expect(
      order.accept({
        ...signal,
        attemptId: 'attempt-3',
        attemptNumber: 3,
        sequence: 9007199254740997n,
      }),
    ).toBe(true);
  });

  it('keeps a newer backend result when an earlier request completes late', () => {
    expect(mergeStructureRunSummary(summary, { ...summary, eventSequence: 9007199254740992n })).toBe(summary);
    const next = { ...summary, attemptId: 'attempt-3', attemptNumber: 3, eventSequence: 9007199254740995n };
    expect(mergeStructureRunSummary(next, summary)).toBe(next);
    expect(mergeStructureRunSummary(summary, next)).toBe(next);
  });
});
