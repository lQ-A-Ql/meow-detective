import type { StructureActivityPage, StructureTargetPage } from '@/types/structureRun';
import { exactLineageInteger, LineagePageError } from './lineage-page';

export interface StructureResultPosition {
  cursor?: string;
  snapshot?: { attemptId: string; queryVersion: string; highWater: string };
}

export function structureResultPage<T extends StructureTargetPage | StructureActivityPage>(
  runId: string,
  attemptId: string,
  position: StructureResultPosition,
  page: T,
) {
  if (page.runId !== runId || page.attemptId !== attemptId) throw new LineagePageError('snapshot_changed');
  const snapshot = {
    attemptId: page.attemptId,
    queryVersion: page.queryVersion,
    highWater: exactLineageInteger(page.eventSequence),
  };
  if (
    position.snapshot &&
    (snapshot.attemptId !== position.snapshot.attemptId ||
      snapshot.queryVersion !== position.snapshot.queryVersion ||
      snapshot.highWater !== position.snapshot.highWater)
  )
    throw new LineagePageError('snapshot_changed');
  if (page.nextCursor && (page.entries.length === 0 || page.nextCursor === position.cursor)) {
    throw new LineagePageError('invalid_page');
  }
  return { ...page, nextPosition: page.nextCursor ? { cursor: page.nextCursor, snapshot } : undefined };
}
