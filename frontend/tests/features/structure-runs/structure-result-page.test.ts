import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { TargetPageSchema } from '@/gen/proto/meow/structure/targets/v1/targets_pb';
import { TargetStatus } from '@/gen/proto/meow/structure/v1/run_pb';
import { targetPage } from '@/lib/api/structure-page-codec';
import { structureResultPage } from '@/features/structure-runs/structure-result-page';
import { coverageSummaries } from '../../fixtures/structure-coverage';

function page() {
  return targetPage(
    create(TargetPageSchema, {
      snapshot: {
        caseId: 'case',
        runId: 'run',
        attemptId: 'attempt',
        queryVersion: 'targets-query',
        eventSequence: 9007199254740993n,
        nextCursor: 'next',
      },
      entries: [
        { result: { targetId: 'target', status: TargetStatus.NEEDS_EVIDENCE, coverage: coverageSummaries.unresolved } },
      ],
    }),
  );
}

describe('target page identity', () => {
  it('pins the actual attempt, version and bigint high-water', () => {
    const first = structureResultPage('run', 'attempt', {}, page());
    expect(first.nextPosition?.snapshot.highWater).toBe(9007199254740993n);
    for (const patch of [
      { runId: 'other' },
      { attemptId: 'old' },
      { queryVersion: 'later' },
      { eventSequence: 9007199254740994n },
    ]) {
      expect(() => structureResultPage('run', 'attempt', first.nextPosition!, { ...page(), ...patch })).toThrow();
    }
    expect(
      structureResultPage('run', 'attempt', first.nextPosition!, { ...page(), nextCursor: undefined }).entries,
    ).toHaveLength(1);
  });
});
