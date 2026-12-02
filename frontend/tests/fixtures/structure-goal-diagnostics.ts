import type { StructureGoalMetadata } from '@/types/structureGoal';
import { goalIdentity, type GoalMetadataEntry } from '@/features/structure-runs/goal-event-page';

export const goalWorkKey = `structure-work-v1-${'a'.repeat(64)}`;
export const goalReceipt = `snapshot-analysis-receipt-v1-${'b'.repeat(64)}`;

export const verifiedRangeGoal: StructureGoalMetadata = {
  consumerId: 'consumer',
  goal: 'range_read',
  status: 'verified',
};

export const missingAnalysisGoal: StructureGoalMetadata = {
  consumerId: 'consumer',
  goal: 'analyze',
  profileId: 'native-artifacts',
  status: 'needs_evidence',
  errorJson: '{"kind":"missing_producer","producerId":"native-processing/process-artifacts"}',
  diagnostic: { kind: 'missing_producer', producerId: 'native-processing/process-artifacts' },
};

export function goalEntry(metadata: StructureGoalMetadata, sequence = '9007199254740993'): GoalMetadataEntry {
  return {
    key: goalIdentity(metadata),
    metadata,
    sequence,
    start: {
      snapshot: { queryVersion: 'events-version', highWater: '9007199254741000' },
    },
  };
}
