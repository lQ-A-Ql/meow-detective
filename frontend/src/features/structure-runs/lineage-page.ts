import type { EvidenceLineageEntry, EvidenceLineagePage, EvidenceLineageRequest } from '@/types/evidenceLineage';
import type { StructureTarget } from '@/types/structureRun';
import { equals } from '@bufbuild/protobuf';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { Direction } from '@/gen/proto/meow/lineage/v1/lineage_pb';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { evidenceCaseId } from '@/lib/evidence-reference';
import { referenceKey } from '@/lib/api/lineage-codec';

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
  subject: EvidenceRef;
  direction: 'forward' | 'reverse';
  includeExecution: boolean;
}

export interface LineagePosition {
  cursor?: string;
  snapshot?: { manifestSha256: string; highWater: bigint };
}

export function lineageSubjectChoices(target: Pick<StructureTarget, 'lineageSubjects' | 'sourceLineageSubjects'>) {
  return [
    ...target.lineageSubjects.map((subject) => ({
      subject,
      source: false,
      direction: 'reverse' as const,
    })),
    ...target.sourceLineageSubjects.map((subject) => ({
      subject,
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
    caseId: evidenceCaseId(selection.subject),
    subject: selection.subject,
    direction: selection.direction === 'forward' ? Direction.FORWARD : Direction.REVERSE,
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

export function exactLineageInteger(value: bigint): string {
  if (value < 0n || value > 18446744073709551615n) {
    throw new LineagePageError('invalid_page');
  }
  return value.toString();
}

function entryKey(entry: EvidenceLineageEntry): string {
  switch (entry.kind) {
    case 'node':
      return `${entry.kind}:${referenceKey(entry.summary.reference.reference)}`;
    case 'fact':
      return JSON.stringify([entry.kind, entry.identity.caseId, entry.identity.logicalKey, entry.identity.versionId]);
    case 'support':
    case 'execution':
      return `${entry.kind}:${entry.summary.linkId}`;
  }
}

export function projectLineagePage(selection: LineageSelection, position: LineagePosition, page: EvidenceLineagePage) {
  if (!equals(EvidenceRefSchema, page.subject, selection.subject)) throw new LineagePageError('snapshot_changed');
  const snapshot = { manifestSha256: page.manifestSha256, highWater: page.highWater };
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
