import { create, toJsonString } from '@bufbuild/protobuf';
import { EvidenceRefSchema, ReceiptKind } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { ScopeSchema, EntrySchema, LineagePageSchema } from '@/gen/proto/meow/lineage/v1/lineage_pb';
import { entry, page, reference } from '@/lib/api/lineage-codec';
import type { EvidenceLineageEntry } from '@/types/evidenceLineage';
import type { LineageScope, LineageSelection } from '@/features/structure-runs/lineage-page';
import { coverageSummaries } from './structure-coverage';
import { NativeVersionSchema } from '@/gen/proto/meow/structure/operations/v1/operations_pb';

export const lineageScope: LineageScope = {
  caseId: 'case',
  runId: 'run',
  attemptId: 'attempt',
  sessionVersion: 'session',
  queryVersion: 'run-version',
};
const sourceEvidence = create(EvidenceRefSchema, {
  target: { case: 'sourceRevision', value: { caseId: 'case', sourceId: 'source', revision: 18446744073709551615n } },
});
export const sourceReference = reference(sourceEvidence);
export const lineageSelection: LineageSelection = {
  subject: sourceEvidence,
  direction: 'reverse',
  includeExecution: true,
};
export const lineageByteScope = create(ScopeSchema, {
  space: 'bytes',
  targetSize: 18446744073709551615n,
  ranges: [{ start: 9007199254740993n, length: 4096n }],
});
const nativeVersion = create(NativeVersionSchema, {
  version: { case: 'lvmCommitted', value: { vgUuid: 'volume-group', seqno: 18446744073709551615n } },
});
export const lineageNativeVersionText = toJsonString(NativeVersionSchema, nativeVersion);
export const lineageEntries: EvidenceLineageEntry[] = [
  entry(
    create(EntrySchema, {
      entry: {
        case: 'node',
        value: {
          depth: 0,
          linked: true,
          summary: { reference: sourceEvidence, availability: { available: true } },
        },
      },
    }),
  ),
  entry(
    create(EntrySchema, {
      entry: {
        case: 'fact',
        value: {
          identity: { caseId: 'case', logicalKey: 'native-range', versionId: 'fact-version' },
          contentSha256: 'a'.repeat(64),
          relation: 'observation',
          ledgerSequence: 9007199254740993n,
          summary: {
            subject: sourceEvidence,
            predicate: 'native-range',
            confidence: 'corroborated',
            scope: lineageByteScope,
            nativeVersions: [nativeVersion],
            assessmentRule: 'native-rule',
            parserId: 'native-parser',
            parserVersion: '1',
            policyVersion: '1',
          },
        },
      },
    }),
  ),
  entry(
    create(EntrySchema, {
      entry: {
        case: 'support',
        value: {
          summary: {
            linkId: 'support',
            assertion: { caseId: 'case', logicalKey: 'native-range', versionId: 'fact-version' },
            relation: 'native_recovery',
            subject: sourceEvidence,
            input: sourceEvidence,
            required: true,
            group: {
              groupId: 'joint-group',
              memberCount: 2n,
              scope: lineageByteScope,
              semantics: {
                semantics: {
                  case: 'nativeRecovery',
                  value: {
                    algorithmId: 'native-recovery',
                    algorithmVersion: '1',
                    parametersSha256: 'b'.repeat(64),
                    versionWitnessSha256: 'c'.repeat(64),
                    versionConditions: ['original-object-version'],
                  },
                },
              },
            },
            member: { role: 'parity', slot: 0, scope: lineageByteScope, evidence: sourceEvidence },
          },
        },
      },
    }),
  ),
  entry(
    create(EntrySchema, {
      entry: {
        case: 'execution',
        value: {
          summary: {
            linkId: 'execution',
            subject: sourceEvidence,
            runId: 'run',
            workKey: 'work',
            attemptId: 'attempt',
            receipt: {
              id: 'receipt',
              kind: ReceiptKind.READ_VERIFICATION,
              generation: {
                sourceRevision: { caseId: 'case', sourceId: 'source', revision: 18446744073709551615n },
                generation: 'catalog',
              },
            },
            owner: 'owner',
            verificationKind: 'range_coverage',
            scope: lineageByteScope,
            coverage: coverageSummaries.bytes,
            coverageComplete: false,
          },
        },
      },
    }),
  ),
];

export function lineagePage(entries = lineageEntries, nextCursor?: string) {
  const base = page(
    create(LineagePageSchema, {
      subject: lineageSelection.subject,
      manifestSha256: 'd'.repeat(64),
      highWater: 9007199254740993n,
      nodesVisited: 18446744073709551615n,
      edgesVisited: 9007199254740993n,
      nextCursor,
    }),
  );
  return { ...base, entries };
}
