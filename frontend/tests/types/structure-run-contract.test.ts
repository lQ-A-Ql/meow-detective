import { describe, expect, expectTypeOf, it } from 'vitest';
import type {
  StructureCoverageDetails,
  StructureCoverageSummary,
  StructureSequenceRange,
} from '@/types/structureCoverage';
import type { StructureGoalResultRecordedEvent, StructureGoalSupportRecordedEvent } from '@/types/structureGoal';
import type { StructureRunEvent, StructureRunEventPayload, StructureTarget } from '@/types/structureRun';
import { coverageSummaries } from '../fixtures/structure-coverage';

describe('structure run transport type mirrors', () => {
  it('requires a typed target coverage summary and keeps all counters as text', () => {
    expectTypeOf<StructureTarget['coverageSummary']>().toEqualTypeOf<StructureCoverageSummary>();
    type Bytes = Extract<StructureCoverageDetails, { space: 'bytes' }>;
    expectTypeOf<Bytes['targetSize']>().toEqualTypeOf<string>();
    expectTypeOf<Bytes['requestedBytes']>().toEqualTypeOf<string>();
    expectTypeOf<Bytes['verifiedBytes']>().toEqualTypeOf<string>();
    expectTypeOf<StructureSequenceRange['first']>().toEqualTypeOf<string>();
    expectTypeOf<StructureSequenceRange['lastInclusive']>().toEqualTypeOf<string>();
    const coverageJson =
      '{"space":"unresolved","coverage":{"kind":"block","viewId":"unresolved-input","range":{"start":9007199254740993,"length":4096}}}';
    const target = {
      targetId: 'typed-target',
      status: 'needs_evidence',
      coverageSummary: coverageSummaries.unresolved,
      lineageSubjects: [],
      sourceLineageSubjects: [],
      coverageJson,
      resultJson: `{"targetId":"typed-target","status":"needs_evidence","requiredCapabilities":["block_range"],"coverage":${coverageJson},"evidenceIds":[],"error":{"kind":"required_dependency_failed"}}`,
    } satisfies StructureTarget;
    expect(target.coverageSummary.coverage.selector.range.start).toBe('9007199254740993');
    expect(target.coverageJson).toContain('"start":9007199254740993');
  });

  it('includes the metadata and support event types from their single owning module', () => {
    expectTypeOf<
      Extract<StructureRunEventPayload, { kind: 'goal_result_recorded' }>
    >().toEqualTypeOf<StructureGoalResultRecordedEvent>();
    expectTypeOf<
      Extract<StructureRunEventPayload, { kind: 'goal_support_recorded' }>
    >().toEqualTypeOf<StructureGoalSupportRecordedEvent>();
    const errorJson =
      '{"kind":"target","failure":{"kind":"resource_limit","resource":"bytes","required":18446744073709551615,"limit":9007199254740993}}';
    const metadata = {
      runId: 'run',
      attemptId: 'attempt',
      sequence: '9007199254740993',
      event: {
        kind: 'goal_result_recorded',
        result: {
          consumerId: 'consumer',
          goal: 'analyze',
          profileId: 'native-artifacts',
          status: 'needs_evidence',
          errorJson,
        },
      },
    } satisfies StructureRunEvent;
    const support = {
      runId: 'run',
      attemptId: 'attempt',
      sequence: '9007199254740994',
      event: {
        kind: 'goal_support_recorded',
        support: {
          consumerId: 'consumer',
          goal: 'analyze',
          profileId: 'native-artifacts',
          workKey: 'work',
          evidenceId: 'receipt',
        },
      },
    } satisfies StructureRunEvent;
    expect(metadata.event.result.errorJson).toBe(errorJson);
    expect(metadata.sequence).toBe('9007199254740993');
    expect(support.event.support).toEqual({
      consumerId: 'consumer',
      goal: 'analyze',
      profileId: 'native-artifacts',
      workKey: 'work',
      evidenceId: 'receipt',
    });
    expect('workKeys' in metadata.event.result).toBe(false);
    expect('evidenceIds' in metadata.event.result).toBe(false);
  });
});
