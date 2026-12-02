import { describe, expect, it } from 'vitest';
import {
  lineageRequest,
  lineageScopeKey,
  lineageSubjectChoices,
  nextLineagePositions,
  projectLineagePage,
} from '@/features/structure-runs/lineage-page';
import { lineagePage, lineageScope, lineageSelection } from '../../fixtures/evidence-lineage';

describe('bounded source relation pages', () => {
  it('uses the existing query with fixed reference text and explicit traversal budgets', () => {
    const request = lineageRequest(lineageSelection, {});
    expect(request.subjectJson).toBe(lineageSelection.subjectJson);
    expect(request).toMatchObject({ direction: 'reverse', maxDepth: 8, maxNodes: 64, maxEdges: 256, pageSize: 32 });
    expect(request.includeExecution).toBe(true);
  });

  it('retains exact ledger high-water and rejects changed manifests on continuation', () => {
    const first = projectLineagePage(lineageSelection, {}, lineagePage(undefined, 'opaque-next'));
    expect(first.snapshot.highWater).toBe('9007199254740993');
    const second = projectLineagePage(lineageSelection, first.next!, lineagePage([]));
    expect(second.snapshot).toEqual(first.snapshot);
    for (const patch of [{ highWater: '9007199254740994' }, { manifestSha256: 'f'.repeat(64) }, { subjectJson: '{}' }])
      expect(() => projectLineagePage(lineageSelection, first.next!, { ...lineagePage([]), ...patch })).toThrow();
  });

  it('invalidates scope on attempt, case, query version or reconnect and preserves empty bounded continuations', () => {
    for (const patch of [
      { caseId: 'next-case' },
      { attemptId: 'next-attempt' },
      { sessionVersion: 'reconnected' },
      { queryVersion: 'next' },
    ])
      expect(lineageScopeKey({ ...lineageScope, ...patch })).not.toBe(lineageScopeKey(lineageScope));
    expect(projectLineagePage(lineageSelection, {}, lineagePage([], 'budget-next')).next?.cursor).toBe('budget-next');
    expect(() => projectLineagePage(lineageSelection, {}, { ...lineagePage(), highWater: '01' })).toThrow();
  });

  it('keeps the first page snapshot when navigating back after the ledger advances', () => {
    const first = projectLineagePage(lineageSelection, {}, lineagePage(undefined, 'next'));
    const positions = nextLineagePositions([{}], 0, first);
    expect(positions[0].snapshot).toEqual(first.snapshot);
    expect(() =>
      projectLineagePage(lineageSelection, positions[0], {
        ...lineagePage(),
        highWater: '9007199254740994',
      }),
    ).toThrow();
  });

  it('keeps a genuine Source reference separate and queries its dependent facts without creating a Target', () => {
    const choices = lineageSubjectChoices({
      lineageSubjects: [],
      sourceLineageSubjects: [lineageSelection.subjectJson],
    });
    expect(choices).toEqual([
      {
        subjectJson: lineageSelection.subjectJson,
        source: true,
        direction: 'forward',
      },
    ]);
    expect(lineageRequest({ ...lineageSelection, direction: choices[0].direction }, {}).subjectJson).toBe(
      lineageSelection.subjectJson,
    );
  });
});
