import { describe, expect, it } from 'vitest';
import i18n from '../../src/i18n';
import { errorMessage, isApiErrorDto } from '../../src/lib/errors';
import { coverageSummaryModel } from '../../src/features/structure-runs/coverage-summary';
import { goalDiagnosticRows } from '../../src/features/structure-runs/goal-diagnostics-model';
import { metadataPage } from '../../src/features/structure-runs/goal-event-page';
import { lineageRequest, lineageSubjectChoices } from '../../src/features/structure-runs/lineage-page';
import { structureResultPage } from '../../src/features/structure-runs/structure-result-page';
import type { StructureActivityPage, StructureRunEventPage, StructureTargetPage } from '../../src/types/structureRun';
import { coverageSummaries } from '../fixtures/structure-coverage';

const maximum = '18446744073709551615';
const beyondSafeInteger = '9007199254740993';
const errorJson = `{"kind":"target","failure":{"kind":"resource_limit","resource":"bytes","required":${maximum},"limit":${beyondSafeInteger}}}`;
const sourceReference = `{"kind":"source_revision","sourceRevision":{"caseId":"case","sourceId":"source","revision":${maximum}}}`;
const t = i18n.getFixedT('en');

describe('structure domain JSON consumers', () => {
  it('preserves opaque result and reference text through target pagination and lineage request creation', () => {
    const coverage = coverageSummaries.unresolved;
    const coverageJson = `{"space":"unresolved","coverage":${coverage.coverage.selectorJson}}`;
    const resultJson = `{"targetId":"target","status":"needs_evidence","requiredCapabilities":["block_range"],"coverage":${coverageJson},"evidenceIds":[],"error":{"kind":"resource_limit","resource":"bytes","required":${maximum},"limit":${beyondSafeInteger}}}`;
    const wire = {
      runId: 'run',
      attemptId: 'attempt',
      queryVersion: 'query',
      eventSequence: maximum,
      entries: [
        {
          targetId: 'target',
          status: 'needs_evidence',
          coverageJson,
          coverageSummary: coverage,
          lineageSubjects: [],
          sourceLineageSubjects: [sourceReference],
          resultJson,
        },
      ],
    } satisfies StructureTargetPage;
    const received: StructureTargetPage = JSON.parse(JSON.stringify(wire));
    const page = structureResultPage('run', 'attempt', {}, received);
    expect(page.entries[0].resultJson).toBe(resultJson);
    expect(page.entries[0].coverageJson).toBe(coverageJson);
    const choices = lineageSubjectChoices(page.entries[0]);
    expect(choices).toEqual([{ subjectJson: sourceReference, source: true, direction: 'forward' }]);
    const request = lineageRequest({ ...choices[0], includeExecution: true }, {});
    expect(JSON.parse(JSON.stringify(request)).subjectJson).toBe(sourceReference);
    const displayed = coverageSummaryModel(page.entries[0].coverageSummary, t);
    expect(displayed.fields.some((field) => field.text.includes(beyondSafeInteger))).toBe(true);
    expect(displayed.groups[0].lines).toEqual([coverage.coverage.selectorJson]);
    expect(page.eventSequence).toBe(maximum);
  });

  it('preserves activity result and error text through the actual result page projection', () => {
    const wire = {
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
          inputCapabilityIds: [],
          resultJson: errorJson,
          errorJson,
        },
      ],
    } satisfies StructureActivityPage;
    const received: StructureActivityPage = JSON.parse(JSON.stringify(wire));
    const page = structureResultPage('run', 'attempt', {}, received);
    expect(page.entries[0].resultJson).toBe(errorJson);
    expect(page.entries[0].errorJson).toBe(errorJson);
  });

  it('displays exact resource integers from the typed projection after event envelope parsing', () => {
    const wire = {
      runId: 'run',
      attemptId: 'attempt',
      queryVersion: 'query',
      eventSequence: maximum,
      entries: [
        {
          runId: 'run',
          attemptId: 'attempt',
          sequence: maximum,
          event: {
            kind: 'goal_result_recorded',
            result: {
              consumerId: 'consumer',
              goal: 'analyze',
              profileId: 'native-artifacts',
              status: 'failed',
              errorJson,
              diagnostic: {
                kind: 'target',
                failure: {
                  kind: 'resource_limit',
                  resource: 'bytes',
                  required: maximum,
                  limit: beyondSafeInteger,
                },
              },
            },
          },
        },
      ],
    } satisfies StructureRunEventPage;
    const received: StructureRunEventPage = JSON.parse(JSON.stringify(wire));
    const page = metadataPage(
      {
        caseId: 'case',
        runId: 'run',
        attemptId: 'attempt',
        queryVersion: 'query',
        sessionVersion: 'session',
      },
      {},
      received,
    );
    const rows = goalDiagnosticRows(page.entries, t);
    expect(rows[0].diagnostic).toBe('Byte budget exceeded: required 18446744073709551615, limit 9007199254740993');
    expect(page.entries[0].metadata.errorJson).toBe(errorJson);
    expect(page.entries[0].sequence).toBe(maximum);
  });

  it('retains exact public resource error details after native JSON envelope parsing', () => {
    for (const [required, limit] of [
      [beyondSafeInteger, '9007199254740992'],
      [maximum, beyondSafeInteger],
    ]) {
      const message = `Evidence Bytes allocation ${required} exceeds its resource limit ${limit}`;
      const wire = `{"code":"RESOURCE_LIMIT","message":"${message}","category":"validation","details":{"kind":"resource_limit","resource":"bytes","required":"${required}","limit":"${limit}"},"recoverable":true}`;
      const received = JSON.parse(wire);
      expect(isApiErrorDto(received)).toBe(true);
      expect(errorMessage(received)).toBe(message);
      expect(received.details).toEqual({
        kind: 'resource_limit',
        resource: 'bytes',
        required,
        limit,
      });
      expect(typeof received.details.required).toBe('string');
      expect(typeof received.details.limit).toBe('string');
      expect(BigInt(received.details.required)).toBe(BigInt(required));
      expect(BigInt(received.details.limit)).toBe(BigInt(limit));
      expect(JSON.stringify(received)).toBe(wire);
    }
  });
});
