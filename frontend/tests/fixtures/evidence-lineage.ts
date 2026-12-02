import type { EvidenceLineageEntry, EvidenceLineagePage } from '@/types/evidenceLineage';
import type { EvidenceLineageReference, EvidenceLineageScope } from '@/types/evidenceLineageSummary';
import type { LineageScope, LineageSelection } from '@/features/structure-runs/lineage-page';
import { coverageSummaries, nativeVersionText } from './structure-coverage';

export const lineageScope: LineageScope = {
  caseId: 'case',
  runId: 'run',
  attemptId: 'attempt',
  sessionVersion: 'session',
  queryVersion: 'run-version',
};
export const sourceReference: EvidenceLineageReference = {
  referenceJson:
    '{"kind":"source_revision","sourceRevision":{"caseId":"case","sourceId":"source","revision":18446744073709551615}}',
  kind: 'source_revision',
  caseId: 'case',
  sourceId: 'source',
  revision: '18446744073709551615',
};
export const lineageSelection: LineageSelection = {
  subjectJson: sourceReference.referenceJson,
  direction: 'reverse',
  includeExecution: true,
};
export const lineageByteScope: EvidenceLineageScope = {
  space: 'bytes',
  targetSize: '18446744073709551615',
  ranges: [{ start: '9007199254740993', length: '4096' }],
};
export const lineageEntries: EvidenceLineageEntry[] = [
  {
    kind: 'node',
    referenceJson: sourceReference.referenceJson,
    depth: 0,
    availabilityJson: '{"status":"available"}',
    linked: true,
    summary: { reference: sourceReference, availability: { status: 'available' } },
  },
  {
    kind: 'fact',
    identityJson: '{"versionId":"fact-version"}',
    contentSha256: 'a'.repeat(64),
    definitionJson: '{"private":"C:\\\\private-host\\\\secret","nativeVersion":18446744073709551615}',
    relation: 'observation',
    ledgerSequence: '9007199254740993',
    summary: {
      subject: sourceReference,
      predicate: 'native-range',
      confidence: 'corroborated',
      scope: lineageByteScope,
      nativeVersions: [nativeVersionText],
      assessmentRule: 'native-rule',
      parserId: 'native-parser',
      parserVersion: '1',
      policyVersion: '1',
    },
  },
  {
    kind: 'support',
    linkJson: '{"id":"support","hidden":"C:\\\\private-host\\\\secret"}',
    summary: {
      linkId: 'support',
      assertionVersionId: 'fact-version',
      relation: 'native_recovery',
      subject: sourceReference,
      input: sourceReference,
      required: true,
      group: {
        groupId: 'joint-group',
        memberCount: '2',
        scope: lineageByteScope,
        semantics: {
          kind: 'native_recovery',
          algorithmId: 'native-recovery',
          algorithmVersion: '1',
          parametersSha256: 'b'.repeat(64),
          versionWitnessSha256: 'c'.repeat(64),
          versionConditions: ['original-object-version'],
        },
      },
      member: { role: 'parity', slot: 0, scope: lineageByteScope },
    },
  },
  {
    kind: 'execution',
    linkJson: '{"id":"execution","hidden":"C:\\\\private-host\\\\secret"}',
    summary: {
      linkId: 'execution',
      subject: sourceReference,
      runId: 'run',
      workKey: 'work',
      attemptId: 'attempt',
      receiptId: 'receipt',
      verificationKind: 'range_coverage',
      scope: lineageByteScope,
      coverage: coverageSummaries.bytes,
    },
  },
];

export function lineagePage(entries = lineageEntries, nextCursor?: string): EvidenceLineagePage {
  return {
    subjectJson: lineageSelection.subjectJson,
    manifestSha256: 'd'.repeat(64),
    highWater: '9007199254740993',
    entries,
    nodesVisited: '18446744073709551615',
    edgesVisited: '9007199254740993',
    stopReasons: [],
    nextCursor,
  };
}
