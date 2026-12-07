import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { EventPageSchema, RunEventSchema } from '@/gen/proto/meow/structure/events/v1/events_pb';
import type { MessageInitShape } from '@bufbuild/protobuf';
import { Goal } from '@/gen/proto/meow/structure/primitives/v1/primitives_pb';
import { TargetStatus } from '@/gen/proto/meow/structure/v1/run_pb';
import { eventPage } from '@/lib/api/structure-page-codec';
import {
  metadataPage,
  supportPage,
  collectGoalMetadata,
  GoalEventPageError,
} from '@/features/structure-runs/goal-event-page';
const scope = { caseId: 'case', runId: 'run', attemptId: 'current', queryVersion: 'run', sessionVersion: 'session' };
const metadata = {
  case: 'goalResultRecorded' as const,
  value: {
    consumerId: 'consumer',
    goal: Goal.ANALYZE,
    profileId: 'native-artifacts',
    status: TargetStatus.NEEDS_EVIDENCE,
    error: { failure: { case: 'missingProducer' as const, value: 'native-processing/process-artifacts' } },
  },
};

function page(events: MessageInitShape<typeof RunEventSchema>[], cursor?: string) {
  return eventPage(
    create(EventPageSchema, {
      snapshot: {
        caseId: 'case',
        runId: 'run',
        attemptId: 'current',
        queryVersion: 'events',
        eventSequence: 18446744073709551615n,
        nextCursor: cursor,
      },
      entries: events.map((event) => ({ runId: 'run', attemptId: 'current', ...event })),
    }),
  );
}

describe('generated goal event pages', () => {
  it('retains exact sequences and separates previous attempts', () => {
    const projected = metadataPage(
      scope,
      {},
      page(
        [
          { sequence: 9007199254740993n, event: metadata },
          { sequence: 9007199254740994n, attemptId: 'old', event: metadata },
        ],
        'next',
      ),
    );
    expect(projected.entries).toHaveLength(1);
    expect(projected.entries[0].sequence).toBe(9007199254740993n);
    expect(projected.next?.afterSequence).toBe(9007199254740994n);
    expect(projected.snapshot.highWater).toBe(18446744073709551615n);
  });
  it('rejects changed snapshots and repeated event positions', () => {
    const first = metadataPage(scope, {}, page([{ sequence: 1n, event: metadata }], 'next'));
    expect(() =>
      metadataPage(scope, first.next!, { ...page([{ sequence: 2n, event: metadata }]), queryVersion: 'changed' }),
    ).toThrow(GoalEventPageError);
    expect(() =>
      metadataPage(
        scope,
        {},
        page([
          { sequence: 2n, event: metadata },
          { sequence: 2n, event: metadata },
        ]),
      ),
    ).toThrow();
    expect(() => collectGoalMetadata([first, first])).toThrow();
  });
  it('selects support by consumer, goal and profile', () => {
    const first = metadataPage(scope, {}, page([{ sequence: 1n, event: metadata }], 'next'));
    const projected = supportPage(
      scope,
      first.entries[0],
      first.next!,
      page([
        {
          sequence: 2n,
          event: {
            case: 'goalSupportRecorded',
            value: { consumerId: 'consumer', goal: Goal.ANALYZE, profileId: 'native-artifacts', workKey: 'work' },
          },
        },
      ]),
    );
    expect(projected.entries[0].workKey).toBe('work');
  });
});
