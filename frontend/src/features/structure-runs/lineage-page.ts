import type { EvidenceLineageEntry, EvidenceLineagePage, EvidenceLineageRequest } from '@/types/evidenceLineage';
import type { StructureTarget } from '@/types/structureRun';

export const LINEAGE_PAGE_SIZE = 32;
export const LINEAGE_PAGE_BYTES = 1024 * 1024;

export interface LineageScope {
  caseId: string;
  runId: string;
  attemptId: string;
  sessionVersion: string;
  queryVersion: string;
}

export interface LineageSelection {
  subjectJson: string;
  direction: 'forward' | 'reverse';
  includeExecution: boolean;
}

export interface LineagePosition {
  cursor?: string;
  snapshot?: { manifestSha256: string; highWater: string };
}

export function lineageSubjectChoices(target: Pick<StructureTarget, 'lineageSubjects' | 'sourceLineageSubjects'>) {
  return [
    ...target.lineageSubjects.map((subjectJson) => ({ subjectJson, source: false, direction: 'reverse' as const })),
    ...target.sourceLineageSubjects.map((subjectJson) => ({
      subjectJson,
      source: true,
      direction: 'forward' as const,
    })),
  ];
}

export class LineagePageError extends Error {
  constructor(public readonly reason: 'invalid_page' | 'snapshot_changed') {
    super(reason);
    this.name = 'LineagePageError';
  }
}

export function lineageScopeKey(scope: LineageScope) {
  return JSON.stringify([scope.caseId, scope.runId, scope.attemptId, scope.sessionVersion, scope.queryVersion]);
}

export function lineageRequest(selection: LineageSelection, position: LineagePosition): EvidenceLineageRequest {
  return {
    subjectJson: selection.subjectJson,
    direction: selection.direction,
    relations: [],
    maxDepth: 8,
    maxNodes: 64,
    maxEdges: 256,
    pageSize: LINEAGE_PAGE_SIZE,
    pageBytes: LINEAGE_PAGE_BYTES,
    includeExecution: selection.includeExecution,
    cursor: position.cursor,
  };
}

export function exactLineageInteger(value: string): string {
  if (!value.length || value.length > 20) throw new LineagePageError('invalid_page');
  const integer = BigInt(value);
  if (integer < 0n || integer > 18446744073709551615n || integer.toString() !== value) {
    throw new LineagePageError('invalid_page');
  }
  return value;
}

function entryKey(entry: EvidenceLineageEntry): string {
  switch (entry.kind) {
    case 'node':
      return `${entry.kind}:${entry.referenceJson}`;
    case 'fact':
      return `${entry.kind}:${entry.identityJson}`;
    case 'support':
    case 'execution':
      return `${entry.kind}:${entry.summary.linkId}`;
  }
}

export function projectLineagePage(selection: LineageSelection, position: LineagePosition, page: EvidenceLineagePage) {
  if (page.subjectJson !== selection.subjectJson) throw new LineagePageError('snapshot_changed');
  const snapshot = { manifestSha256: page.manifestSha256, highWater: exactLineageInteger(page.highWater) };
  if (
    position.snapshot &&
    (snapshot.manifestSha256 !== position.snapshot.manifestSha256 || snapshot.highWater !== position.snapshot.highWater)
  ) {
    throw new LineagePageError('snapshot_changed');
  }
  exactLineageInteger(page.nodesVisited);
  exactLineageInteger(page.edgesVisited);
  if (
    page.entries.length > LINEAGE_PAGE_SIZE ||
    new Set(page.entries.map(entryKey)).size !== page.entries.length ||
    (page.nextCursor !== undefined && (!page.nextCursor || page.nextCursor === position.cursor))
  ) {
    throw new LineagePageError('invalid_page');
  }
  return {
    ...page,
    next: page.nextCursor ? { cursor: page.nextCursor, snapshot } : undefined,
    snapshot,
  };
}

export function nextLineagePositions(
  positions: LineagePosition[],
  index: number,
  page: ReturnType<typeof projectLineagePage>,
): LineagePosition[] {
  if (!page.next) throw new LineagePageError('invalid_page');
  return [...positions.slice(0, index), { ...positions[index], snapshot: page.snapshot }, page.next];
}
