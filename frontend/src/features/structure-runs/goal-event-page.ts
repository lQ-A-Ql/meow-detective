import type { StructureGoalMetadata, StructureGoalSupport } from '@/types/structureGoal';
import type { StructureRunEventPage } from '@/types/structureRun';

export const GOAL_EVENT_PAGE_LIMIT = 128;
export const GOAL_EVENT_PAGE_BYTES = 256 * 1024;

export interface GoalQueryScope {
  caseId: string;
  runId: string;
  attemptId: string;
  queryVersion: string;
  sessionVersion: string;
}

export interface GoalEventSnapshot {
  queryVersion: string;
  highWater: string;
}

export interface GoalEventPosition {
  cursor?: string;
  afterSequence?: string;
  snapshot?: GoalEventSnapshot;
}

export interface GoalMetadataEntry {
  key: string;
  sequence: string;
  metadata: StructureGoalMetadata;
  start: GoalEventPosition;
}

export interface GoalMetadataPage {
  entries: GoalMetadataEntry[];
  snapshot: GoalEventSnapshot;
  next?: GoalEventPosition;
}

export interface GoalSupportPage {
  entries: StructureGoalSupport[];
  snapshot: GoalEventSnapshot;
  next?: GoalEventPosition;
}

export class GoalEventPageError extends Error {
  constructor(public readonly reason: 'invalid_page' | 'snapshot_changed') {
    super(reason);
    this.name = 'GoalEventPageError';
  }
}

export function goalScopeKey(scope: GoalQueryScope): string {
  return JSON.stringify([scope.caseId, scope.runId, scope.attemptId, scope.queryVersion, scope.sessionVersion]);
}

export function goalIdentity(goal: Pick<StructureGoalMetadata, 'consumerId' | 'goal' | 'profileId'>): string {
  return JSON.stringify([goal.consumerId, goal.goal, goal.profileId ?? null]);
}

function sequence(value: string): bigint {
  if (value.length === 0 || value.length > 20) throw new GoalEventPageError('invalid_page');
  const parsed = BigInt(value);
  if (parsed < 0n || parsed > 18446744073709551615n || parsed.toString() !== value) {
    throw new GoalEventPageError('invalid_page');
  }
  return parsed;
}

function validatePage(scope: GoalQueryScope, position: GoalEventPosition, page: StructureRunEventPage) {
  if (page.runId !== scope.runId || page.attemptId !== scope.attemptId) {
    throw new GoalEventPageError('snapshot_changed');
  }
  const snapshot = { queryVersion: page.queryVersion, highWater: page.eventSequence };
  if (
    position.snapshot &&
    (snapshot.queryVersion !== position.snapshot.queryVersion || snapshot.highWater !== position.snapshot.highWater)
  ) {
    throw new GoalEventPageError('snapshot_changed');
  }
  const highWater = sequence(snapshot.highWater);
  let last = sequence(position.afterSequence ?? '0');
  if (last > highWater || page.entries.length > GOAL_EVENT_PAGE_LIMIT) {
    throw new GoalEventPageError('invalid_page');
  }
  for (const event of page.entries) {
    const current = sequence(event.sequence);
    if (event.runId !== scope.runId || current <= last || current > highWater) {
      throw new GoalEventPageError('invalid_page');
    }
    last = current;
  }
  if (page.nextCursor && (page.entries.length === 0 || page.nextCursor === position.cursor)) {
    throw new GoalEventPageError('invalid_page');
  }
  const next = page.nextCursor ? { cursor: page.nextCursor, afterSequence: last.toString(), snapshot } : undefined;
  return { snapshot, next };
}

export function metadataPage(
  scope: GoalQueryScope,
  position: GoalEventPosition,
  page: StructureRunEventPage,
): GoalMetadataPage {
  const validated = validatePage(scope, position, page);
  const entries: GoalMetadataEntry[] = [];
  for (const event of page.entries) {
    if (event.attemptId === scope.attemptId && event.event.kind === 'goal_result_recorded') {
      entries.push({
        key: goalIdentity(event.event.result),
        sequence: event.sequence,
        metadata: event.event.result,
        start: { snapshot: validated.snapshot },
      });
    }
  }
  return { entries, ...validated };
}

export function supportPage(
  scope: GoalQueryScope,
  selected: GoalMetadataEntry,
  position: GoalEventPosition,
  page: StructureRunEventPage,
): GoalSupportPage {
  const validated = validatePage(scope, position, page);
  const entries: StructureGoalSupport[] = [];
  for (const event of page.entries) {
    if (
      event.attemptId === scope.attemptId &&
      event.event.kind === 'goal_support_recorded' &&
      goalIdentity(event.event.support) === selected.key
    ) {
      if (sequence(event.sequence) <= sequence(selected.sequence)) throw new GoalEventPageError('invalid_page');
      entries.push(event.event.support);
    }
  }
  return { entries, ...validated };
}

export function collectGoalMetadata(pages: GoalMetadataPage[]): GoalMetadataEntry[] {
  const entries = new Map<string, GoalMetadataEntry>();
  for (const page of pages) {
    for (const entry of page.entries) {
      if (entries.has(entry.key)) throw new GoalEventPageError('invalid_page');
      entries.set(entry.key, entry);
    }
  }
  return [...entries.values()];
}
