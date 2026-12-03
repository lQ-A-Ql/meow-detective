import { describe, expect, expectTypeOf, it } from 'vitest';
import type { ApiErrorDto, ErrorCategory } from '../../src/types/common';
import type { EvidenceLineagePage, EvidenceLineageRequest } from '../../src/types/evidenceLineage';
import type { EvidenceLineageKind, EvidenceLineageReference } from '../../src/types/evidenceLineageSummary';
import type { StructureGoalDiagnostic, StructureGoalResult } from '../../src/types/structureGoal';
import type {
  StructureActivityPage,
  StructureReceipt,
  StructureReceiptRequest,
  StructureRunCancelRequest,
  StructureRunEventPage,
  StructureRunInput,
  StructureRunInputRequest,
  StructureRunPageRequest,
  StructureRunRequest,
  StructureRunRetryRequest,
  StructureRunSubmission,
  StructureRunSubmissionResult,
  StructureRunSummary,
  StructureRunU64,
  StructureTargetPage,
} from '../../src/types/structureRun';
import { coverageSummaries } from '../fixtures/structure-coverage';

const maximum = '18446744073709551615';
const beyondSafeInteger = '9007199254740993';
const sourceJson = `{"caseId":"case","sourceId":"source","revision":${maximum}}`;
const generationJson = `{"sourceRevision":${sourceJson},"generation":"generation"}`;
const errorJson = `{"kind":"target","failure":{"kind":"resource_limit","resource":"bytes","required":${maximum},"limit":${beyondSafeInteger}}}`;
const sourceReference = {
  referenceJson: `{"kind":"source_revision","sourceRevision":${sourceJson}}`,
  kind: 'source_revision',
  caseId: 'case',
  sourceId: 'source',
  revision: maximum,
} satisfies EvidenceLineageReference;

function roundTrip<T>(value: T) {
  const serialized = JSON.stringify(value);
  expect(JSON.parse(serialized)).toEqual(value);
  expect(JSON.stringify(JSON.parse(serialized))).toBe(serialized);
}

describe('structure transport JSON round trips', () => {
  it('preserves submission and all query or control request shapes', () => {
    const submissionJson = `{"caseId":"case","inputs":[{"kind":"registered","capture":{"source":${sourceJson},"acquisitionId":"capture"}}],"targets":[{"kind":"block","viewId":"view","range":{"start":${beyondSafeInteger},"length":4096}}],"versionSelection":{"kind":"current"},"goals":["range_read"],"analysisProfiles":[],"resourcePolicy":{"bytes":${maximum},"readers":1,"handles":2,"cpu":1,"ioDomains":1,"priority":"normal","activeWorkItems":32,"pageRows":512,"pageBytes":4096},"adapterHints":[]}`;
    const requests = [
      { submissionJson, clientRequestKey: 'client-request' } satisfies StructureRunSubmission,
      { runId: 'run' } satisfies StructureRunRequest,
      { runId: 'run', cursor: 'cursor', limit: 512, pageBytes: 4194304 } satisfies StructureRunPageRequest,
      { runId: 'run', scope: { kind: 'run' } } satisfies StructureRunCancelRequest,
      { runId: 'run', scope: { kind: 'targets', targetIds: ['target'] } } satisfies StructureRunCancelRequest,
      {
        runId: 'run',
        scope: { kind: 'targets', targetIds: ['target'] },
        clientRequestKey: 'retry-key',
      } satisfies StructureRunRetryRequest,
      { runId: 'run', attemptId: 'attempt', receiptId: 'receipt' } satisfies StructureReceiptRequest,
      { runId: 'run', attemptId: 'attempt', ticketId: 'ticket' } satisfies StructureRunInputRequest,
    ];
    requests.forEach(roundTrip);
    expect(JSON.parse(JSON.stringify(requests))[0].submissionJson).toBe(submissionJson);
  });

  it('keeps result counters, failed activity errors, input results and receipts exact', () => {
    const summary = {
      runId: 'run',
      attemptId: 'attempt',
      state: 'failed',
      attemptNumber: 1,
      eventSequence: maximum,
      queryVersion: 'query',
      targetCount: beyondSafeInteger,
      activityCount: maximum,
      resultJson: errorJson,
    } satisfies StructureRunSummary;
    const activities = {
      runId: 'run',
      attemptId: 'attempt',
      queryVersion: 'query',
      eventSequence: maximum,
      entries: [
        {
          workKey: 'work',
          attemptId: 'attempt',
          targetId: 'target',
          state: 'failed',
          dependencies: [],
          inputCapabilityIds: ['input'],
          errorJson,
        },
      ],
    } satisfies StructureActivityPage;
    const input = {
      runId: 'run',
      attemptId: 'attempt',
      ticketId: 'ticket',
      workKey: 'work',
      inputSubjectId: 'input',
      definitionJson: `{"input":{"caseId":"case","sourceId":"source","revision":${maximum}}}`,
      resultJson: errorJson,
    } satisfies StructureRunInput;
    [
      summary,
      activities,
      input,
      { runId: 'run', attemptId: 'attempt', state: 'queued' } satisfies StructureRunSubmissionResult,
    ].forEach(roundTrip);
    for (const kind of ['range', 'snapshot']) {
      const receipt = {
        runId: 'run',
        attemptId: 'attempt',
        receiptId: 'receipt',
        receiptJson: `{"kind":"${kind}","receipt":{"id":"receipt","attempt":{"attemptId":"attempt","owner":"owner"},"bytesVerified":${maximum}}}`,
      } satisfies StructureReceipt;
      roundTrip(receipt);
    }
    expect(BigInt(summary.targetCount)).toBe(9007199254740993n);
    expect(BigInt(summary.eventSequence)).toBe(18446744073709551615n);
    expectTypeOf<StructureRunSummary['eventSequence']>().toEqualTypeOf<StructureRunU64>();
  });

  it('preserves every EvidenceRef kind as opaque text and an exact display reference', () => {
    const local = {
      caseId: 'case',
      sourceId: 'source',
      revision: maximum,
      generation: 'generation',
      localId: 'local-id',
    };
    const references = {
      source_revision: sourceReference,
      observation: {
        ...sourceReference,
        kind: 'observation',
        observationId: 'observation',
        referenceJson: `{"kind":"observation","sourceRevision":${sourceJson},"observationId":"observation"}`,
      },
      object_version: {
        kind: 'object_version',
        caseId: 'case',
        objectVersionId: 'object-version',
        referenceJson: '{"kind":"object_version","caseId":"case","objectVersionId":"object-version"}',
      },
      file: {
        ...local,
        kind: 'file',
        referenceJson: `{"kind":"file","generation":${generationJson},"fileEntryId":"local-id"}`,
      },
      artifact: {
        ...local,
        kind: 'artifact',
        referenceJson: `{"kind":"artifact","generation":${generationJson},"artifactId":"local-id"}`,
      },
      timeline: {
        ...local,
        kind: 'timeline',
        referenceJson: `{"kind":"timeline","generation":${generationJson},"timelineEventId":"local-id"}`,
      },
      finding: {
        ...local,
        kind: 'finding',
        referenceJson: `{"kind":"finding","generation":${generationJson},"findingId":"local-id"}`,
      },
      report: {
        ...local,
        kind: 'report',
        referenceJson: `{"kind":"report","generation":${generationJson},"reportId":"local-id"}`,
      },
      target: {
        ...local,
        kind: 'target',
        referenceJson: `{"kind":"target","generation":${generationJson},"targetId":"local-id"}`,
      },
      receipt: {
        caseId: 'case',
        sourceId: 'source',
        revision: maximum,
        generation: 'generation',
        kind: 'receipt',
        receiptId: 'receipt',
        referenceJson: `{"kind":"receipt","receipt":{"kind":"snapshot_analysis","generation":${generationJson},"id":"receipt"}}`,
      },
      assertion: {
        kind: 'assertion',
        caseId: 'case',
        assertionVersionId: `evidence-assertion-version-v1-${'a'.repeat(64)}`,
        referenceJson: `{"kind":"assertion","identity":{"caseId":"case","logicalKey":"assertion","versionId":"evidence-assertion-version-v1-${'a'.repeat(64)}"}}`,
      },
    } satisfies Record<EvidenceLineageKind, EvidenceLineageReference>;
    expectTypeOf<keyof typeof references>().toEqualTypeOf<EvidenceLineageKind>();
    for (const reference of Object.values(references)) {
      const request = {
        subjectJson: reference.referenceJson,
        direction: 'reverse',
        relations: ['required_input'],
        maxDepth: 8,
        maxNodes: 32,
        maxEdges: 64,
        pageSize: 16,
        pageBytes: 1048576,
        includeExecution: true,
      } satisfies EvidenceLineageRequest;
      const page = {
        subjectJson: reference.referenceJson,
        manifestSha256: 'a'.repeat(64),
        highWater: maximum,
        nodesVisited: '1',
        edgesVisited: '0',
        stopReasons: [],
        entries: [
          {
            kind: 'node',
            referenceJson: reference.referenceJson,
            depth: 0,
            availabilityJson: '{"status":"available"}',
            linked: true,
            summary: { reference, availability: { status: 'available' } },
          },
        ],
      } satisfies EvidenceLineagePage;
      roundTrip(request);
      roundTrip(page);
      expect(JSON.parse(JSON.stringify(page)).subjectJson).toBe(reference.referenceJson);
    }
  });

  it('retains all nested coverage spaces inside lineage execution responses', () => {
    for (const coverage of Object.values(coverageSummaries)) {
      const page = {
        subjectJson: sourceReference.referenceJson,
        manifestSha256: 'a'.repeat(64),
        highWater: maximum,
        nodesVisited: '1',
        edgesVisited: '1',
        stopReasons: [],
        entries: [
          {
            kind: 'execution',
            linkJson: `{"id":"execution","verification":{"bytes":${maximum}}}`,
            summary: {
              linkId: 'execution',
              subject: sourceReference,
              runId: 'run',
              workKey: 'work',
              attemptId: 'attempt',
              receiptId: 'receipt',
              verificationKind: 'metadata_analysis',
              scope: { space: 'subject', ranges: [] },
              coverage,
            },
          },
        ],
      } satisfies EvidenceLineagePage;
      roundTrip(page);
      expect(JSON.parse(JSON.stringify(page)).entries[0].summary.coverage).toEqual(coverage);
    }
    const coverageJson = `{"space":"unresolved","coverage":{"kind":"block","viewId":"unresolved-input","range":{"start":${beyondSafeInteger},"length":4096}}}`;
    const targets = {
      runId: 'run',
      attemptId: 'attempt',
      queryVersion: 'query',
      eventSequence: maximum,
      entries: [
        {
          targetId: 'target',
          status: 'needs_evidence',
          coverageSummary: coverageSummaries.unresolved,
          coverageJson,
          lineageSubjects: [],
          sourceLineageSubjects: [sourceReference.referenceJson],
          resultJson: `{"targetId":"target","status":"needs_evidence","coverage":${coverageJson}}`,
        },
      ],
    } satisfies StructureTargetPage;
    roundTrip(targets);
  });

  it('keeps original error JSON numeric text separate from decimal diagnostic values', () => {
    const diagnostic = {
      kind: 'target',
      failure: { kind: 'resource_limit', resource: 'bytes', required: maximum, limit: beyondSafeInteger },
    } satisfies StructureGoalDiagnostic;
    const result = {
      consumerId: 'consumer',
      goal: 'analyze',
      profileId: 'native-artifacts',
      status: 'failed',
      workKeys: [],
      evidenceIds: [],
      errorJson,
      diagnostic,
    } satisfies StructureGoalResult;
    const { workKeys: _workKeys, evidenceIds: _evidenceIds, ...metadata } = result;
    const events = {
      runId: 'run',
      attemptId: 'attempt',
      queryVersion: 'query',
      eventSequence: maximum,
      entries: [
        {
          runId: 'run',
          attemptId: 'attempt',
          sequence: maximum,
          event: { kind: 'goal_result_recorded', result: metadata },
        },
      ],
    } satisfies StructureRunEventPage;
    roundTrip(result);
    roundTrip(events);
    expect(JSON.parse(JSON.stringify(events)).entries[0].event.result.errorJson).toBe(errorJson);
    expectTypeOf<typeof diagnostic.failure.required>().toEqualTypeOf<string>();
    expect(BigInt(diagnostic.failure.required)).toBe(18446744073709551615n);
    expect(BigInt(diagnostic.failure.limit)).toBe(9007199254740993n);
  });

  it('preserves public command error categories with the existing API error definition', () => {
    const categories = [
      'validation',
      'unsupported',
      'io',
      'parser',
      'security',
      'external',
      'timeout',
      'cancelled',
      'internal',
    ] as const satisfies readonly ErrorCategory[];
    expectTypeOf<(typeof categories)[number]>().toEqualTypeOf<ErrorCategory>();
    for (const category of categories) {
      const error = {
        code: 'STRUCTURE_QUERY_FAILED',
        message: 'Structure query failed',
        category,
        recoverable: true,
      } satisfies ApiErrorDto;
      roundTrip(error);
    }
  });
});
