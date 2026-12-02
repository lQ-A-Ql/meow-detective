import { describe, expect, it } from 'vitest';
import type { StructureRunEvent, StructureRunEventPage, StructureRunEventPayload } from '@/types/structureRun';
import {
  collectGoalMetadata,
  GoalEventPageError,
  goalScopeKey,
  metadataPage,
  supportPage,
  type GoalQueryScope,
} from '@/features/structure-runs/goal-event-page';

const scope: GoalQueryScope = {
  caseId: 'case',
  runId: 'run',
  attemptId: 'current',
  queryVersion: 'run-summary-version',
  sessionVersion: 'session-1',
};
const workKey = `structure-work-v1-${'a'.repeat(64)}`;
const receipt = 'b'.repeat(64);
const missingAnalysis: StructureRunEventPayload = {
  kind: 'goal_result_recorded',
  result: {
    consumerId: 'consumer',
    goal: 'analyze',
    profileId: 'native-artifacts',
    status: 'needs_evidence',
    errorJson: '{"kind":"missing_producer","producerId":"native-processing/process-artifacts"}',
    diagnostic: { kind: 'missing_producer', producerId: 'native-processing/process-artifacts' },
  },
};

function event(sequence: string, payload: StructureRunEventPayload, attemptId = scope.attemptId): StructureRunEvent {
  return { runId: scope.runId, attemptId, sequence, event: payload };
}

function page(entries: StructureRunEvent[], nextCursor?: string): StructureRunEventPage {
  return {
    runId: scope.runId,
    attemptId: scope.attemptId,
    queryVersion: 'event-query-version',
    eventSequence: '18446744073709551615',
    entries,
    nextCursor,
  };
}

describe('goal event pagination projection', () => {
  it('retains only goal metadata while preserving large sequence strings and its snapshot anchor', () => {
    const response = page(
      [
        event('9007199254740993', { kind: 'state_changed', state: 'running' }),
        event('9007199254740994', missingAnalysis),
        event('9007199254740995', {
          kind: 'goal_support_recorded',
          support: {
            consumerId: 'consumer',
            goal: 'analyze',
            profileId: 'native-artifacts',
            workKey,
            evidenceId: receipt,
          },
        }),
      ],
      'opaque-next',
    );
    const result = metadataPage(scope, {}, response);
    expect(result.entries).toHaveLength(1);
    expect(result.entries[0].metadata).toEqual(missingAnalysis.result);
    expect(result.entries[0].sequence).toBe('9007199254740994');
    expect(result.entries[0].start.snapshot).toEqual({
      queryVersion: 'event-query-version',
      highWater: '18446744073709551615',
    });
    expect(result.next).toEqual({
      cursor: 'opaque-next',
      afterSequence: '9007199254740995',
      snapshot: result.snapshot,
    });
    expect(JSON.stringify(result)).not.toContain('state_changed');
    expect(JSON.stringify(result)).not.toContain('goal_support_recorded');
    expect(JSON.stringify(result)).not.toContain(workKey);
  });

  it('keeps previous attempt results out of the active attempt', () => {
    const result = metadataPage(
      scope,
      {},
      page([event('1', missingAnalysis, 'prior-attempt'), event('2', missingAnalysis)]),
    );
    expect(result.entries).toHaveLength(1);
    expect(result.entries[0].sequence).toBe('2');
  });

  it('rejects changed run, attempt, version and high-water on a continuation', () => {
    const first = metadataPage(scope, {}, page([event('1', missingAnalysis)], 'cursor'));
    const next = page([event('2', { kind: 'state_changed', state: 'running' })]);
    for (const changed of [
      { ...next, runId: 'foreign-run' },
      { ...next, attemptId: 'later-attempt' },
      { ...next, queryVersion: 'another-version' },
      { ...next, eventSequence: '9007199254740995' },
    ]) {
      expect(() => metadataPage(scope, first.next!, changed)).toThrow(GoalEventPageError);
    }
    const actual = metadataPage(scope, first.next!, next);
    expect(actual.snapshot).toEqual(first.snapshot);
    expect(actual.entries).toEqual([]);
    const goal = metadataPage(
      scope,
      first.next!,
      page([
        event('2', {
          kind: 'goal_result_recorded',
          result: { consumerId: 'other-consumer', goal: 'range_read', status: 'verified' },
        }),
      ]),
    ).entries[0];
    expect(goal.start).toEqual({ snapshot: first.snapshot });
  });

  it('rejects repeated, reordered, out-of-bounds and noncanonical event sequences', () => {
    for (const sequences of [['2', '2'], ['2', '1'], ['18446744073709551616'], ['01']]) {
      expect(() =>
        metadataPage(
          scope,
          {},
          page(sequences.map((sequence) => event(sequence, { kind: 'state_changed', state: 'running' }))),
        ),
      ).toThrow();
    }
    expect(() => metadataPage(scope, {}, { ...page([event('2', missingAnalysis)]), eventSequence: '1' })).toThrow();
    expect(() => metadataPage(scope, {}, page([], 'cursor'))).toThrow();
  });

  it('reads only the selected natural goal support and keeps original u64 error text opaque', () => {
    const metadata = metadataPage(scope, {}, page([event('1', missingAnalysis)], 'cursor'));
    const selected = metadata.entries[0];
    const supported = supportPage(
      scope,
      selected,
      metadata.next!,
      page([
        event('2', {
          kind: 'goal_support_recorded',
          support: { consumerId: 'consumer', goal: 'range_read', workKey, evidenceId: receipt },
        }),
        event('3', {
          kind: 'goal_support_recorded',
          support: {
            consumerId: 'consumer',
            goal: 'analyze',
            profileId: 'native-artifacts',
            workKey,
            evidenceId: receipt,
          },
        }),
      ]),
    );
    expect(supported.entries).toHaveLength(1);
    expect(supported.entries[0].workKey).toBe(workKey);
    expect(supported.entries[0].evidenceId).toBe(receipt);
    const errorJson =
      '{"kind":"target","failure":{"kind":"resource_limit","resource":"bytes","required":18446744073709551615,"limit":9007199254740993}}';
    const result = metadataPage(
      scope,
      {},
      page([
        event('1', {
          kind: 'goal_result_recorded',
          result: { ...selected.metadata, errorJson },
        }),
      ]),
    );
    expect(result.entries[0].metadata.errorJson).toBe(errorJson);
  });

  it('rejects conflicting metadata and changes scope identity on reconnect or attempt change', () => {
    const projected = metadataPage(scope, {}, page([event('1', missingAnalysis)]));
    expect(() => collectGoalMetadata([projected, projected])).toThrow(GoalEventPageError);
    expect(goalScopeKey({ ...scope, attemptId: 'retry' })).not.toBe(goalScopeKey(scope));
    expect(goalScopeKey({ ...scope, sessionVersion: 'reconnected' })).not.toBe(goalScopeKey(scope));
    expect(goalScopeKey({ ...scope, caseId: 'another-case' })).not.toBe(goalScopeKey(scope));
  });
});
