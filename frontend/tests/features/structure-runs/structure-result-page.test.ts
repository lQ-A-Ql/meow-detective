import { describe, expect, it } from 'vitest';
import { structureResultPage } from '@/features/structure-runs/structure-result-page';
import type { StructureTargetPage } from '@/types/structureRun';
import { coverageSummaries } from '../../fixtures/structure-coverage';

function page(): StructureTargetPage {
  return {
    runId: 'run',
    attemptId: 'attempt',
    queryVersion: 'targets-query',
    eventSequence: '9007199254740993',
    entries: [
      {
        targetId: 'target',
        status: 'needs_evidence',
        coverageJson: '{}',
        coverageSummary: coverageSummaries.unresolved,
        lineageSubjects: [],
        sourceLineageSubjects: [],
        resultJson: '{}',
      },
    ],
    nextCursor: 'opaque-next',
  };
}

describe('target result page identity', () => {
  it('pins the actual attempt and target query high-water across pages', () => {
    const first = structureResultPage('run', 'attempt', {}, page());
    expect(first.nextPosition?.snapshot.highWater).toBe('9007199254740993');
    for (const changed of [
      { runId: 'other' },
      { attemptId: 'old-attempt' },
      { queryVersion: 'later-query' },
      { eventSequence: '9007199254740994' },
    ])
      expect(() => structureResultPage('run', 'attempt', first.nextPosition!, { ...page(), ...changed })).toThrow();
    expect(
      structureResultPage('run', 'attempt', first.nextPosition!, { ...page(), nextCursor: undefined }).entries,
    ).toHaveLength(1);
  });
});
