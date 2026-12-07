import { describe, expect, it } from 'vitest';
import { Direction } from '@/gen/proto/meow/lineage/v1/lineage_pb';
import {
  lineageRequest,
  lineageSubjectChoices,
  projectLineagePage,
  nextLineagePositions,
} from '@/features/structure-runs/lineage-page';
import { lineagePage, lineageSelection } from '../../fixtures/evidence-lineage';

describe('bounded source relation pages', () => {
  it('carries the complete generated reference and explicit budgets', () => {
    const request = lineageRequest(lineageSelection, {});
    expect(request.subject).toBe(lineageSelection.subject);
    expect(request).toMatchObject({
      caseId: 'case',
      direction: Direction.REVERSE,
      maxDepth: 8,
      maxNodes: 64,
      maxEdges: 256,
      pageSize: 32,
    });
    expect(
      lineageSubjectChoices({ lineageSubjects: [], sourceLineageSubjects: [lineageSelection.subject] })[0].direction,
    ).toBe('forward');
  });
  it('retains bigint high-water and refuses changed manifests', () => {
    const first = projectLineagePage(lineageSelection, {}, lineagePage(undefined, 'next'));
    expect(first.snapshot.highWater).toBe(9007199254740993n);
    const positions = nextLineagePositions([{}], 0, first);
    expect(positions[0].snapshot).toEqual(first.snapshot);
    expect(projectLineagePage(lineageSelection, first.next!, lineagePage([])).snapshot).toEqual(first.snapshot);
    for (const patch of [{ highWater: 9007199254740994n }, { manifestSha256: 'f'.repeat(64) }]) {
      expect(() => projectLineagePage(lineageSelection, positions[0], { ...lineagePage([]), ...patch })).toThrow();
    }
  });
});
