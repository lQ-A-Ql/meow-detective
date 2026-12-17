import type { StructureGoalMetadata } from '@/types/structureGoal';
import { goalIdentity, type GoalMetadataEntry } from '@/features/structure-runs/goal-event-page';
import { create } from '@bufbuild/protobuf';
import { GoalMetadataSchema } from '@/gen/proto/meow/structure/events/v1/events_pb';
import { Goal } from '@/gen/proto/meow/structure/primitives/v1/primitives_pb';
import { TargetStatus } from '@/gen/proto/meow/structure/v1/run_pb';
import { goalMetadata } from '@/lib/api/structure-page-codec';

export const goalWorkKey = `structure-work-v1-${'a'.repeat(64)}`;
export const goalReceipt = `snapshot-analysis-receipt-v2-${'a'.repeat(64)}-${'b'.repeat(64)}`;

export const verifiedRangeGoal: StructureGoalMetadata = goalMetadata(
  create(GoalMetadataSchema, {
    consumerId: 'consumer',
    goal: Goal.RANGE_READ,
    status: TargetStatus.VERIFIED,
  }),
);

export const missingAnalysisGoal: StructureGoalMetadata = goalMetadata(
  create(GoalMetadataSchema, {
    consumerId: 'consumer',
    goal: Goal.ANALYZE,
    profileId: 'native-artifacts',
    status: TargetStatus.NEEDS_EVIDENCE,
    error: { failure: { case: 'missingProducer', value: 'native-processing/process-artifacts' } },
  }),
);

export function goalEntry(metadata: StructureGoalMetadata, sequence = 9007199254740993n): GoalMetadataEntry {
  return {
    key: goalIdentity(metadata),
    metadata,
    sequence,
    start: {
      snapshot: { queryVersion: 'events-version', highWater: 9007199254741000n },
    },
  };
}
