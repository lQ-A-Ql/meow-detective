import type { TargetPage, StructureTarget } from '@/gen/proto/meow/structure/targets/v1/targets_pb';
import type { ActivityPage, StructureActivity } from '@/gen/proto/meow/structure/activities/v1/activities_pb';
import type { EventPage, RunEvent, GoalMetadata, GoalSupport } from '@/gen/proto/meow/structure/events/v1/events_pb';
import { activityState, goalName, targetStatus } from './structure-codec';
import { goalFailure } from './structure-failure-codec';

export function target(value: StructureTarget) {
  if (!value.result?.coverage) throw new Error('Missing target result');
  return { ...value, ...value.result, status: targetStatus(value.result.status), coverage: value.result.coverage };
}

export function activity(value: StructureActivity) {
  return { ...value, state: activityState(value.state) };
}

export function goalMetadata(value: GoalMetadata) {
  return {
    ...value,
    goal: goalName(value.goal),
    status: targetStatus(value.status),
    diagnostic: value.error && goalFailure(value.error),
  };
}

export function goalSupport(
  value: GoalSupport,
): Omit<GoalSupport, '$typeName' | 'goal'> & { goal: ReturnType<typeof goalName> } {
  return {
    consumerId: value.consumerId,
    goal: goalName(value.goal),
    profileId: value.profileId,
    workKey: value.workKey,
    evidenceId: value.evidenceId,
  };
}

export function event(value: RunEvent) {
  const payload = value.event;
  const projected = (() => {
    switch (payload.case) {
      case 'goalResultRecorded':
        return { kind: 'goal_result_recorded' as const, result: goalMetadata(payload.value) };
      case 'goalSupportRecorded':
        return { kind: 'goal_support_recorded' as const, support: goalSupport(payload.value) };
      default:
        return { kind: payload.case };
    }
  })();
  return { ...value, event: projected };
}

function snapshot<
  T extends {
    snapshot?: {
      caseId: string;
      runId: string;
      attemptId: string;
      queryVersion: string;
      eventSequence: bigint;
      nextCursor?: string;
    };
  },
>(value: T) {
  if (!value.snapshot) throw new Error('Missing run page snapshot');
  return value.snapshot;
}

export function targetPage(value: TargetPage) {
  return { ...value, ...snapshot(value), entries: value.entries.map(target) };
}

export function activityPage(value: ActivityPage) {
  return { ...value, ...snapshot(value), entries: value.entries.map(activity) };
}

export function eventPage(value: EventPage) {
  return { ...value, ...snapshot(value), entries: value.entries.map(event) };
}
