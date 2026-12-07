import { CapabilityState, type CapabilityKind, type CapabilityMatrix, type SourceCapability } from '@/types/models';

const statePriority: Record<CapabilityState, number> = {
  [CapabilityState.UNSPECIFIED]: 9,
  [CapabilityState.FAILED]: 0,
  [CapabilityState.CANCELLED]: 1,
  [CapabilityState.RUNNING]: 2,
  [CapabilityState.QUEUED]: 2,
  [CapabilityState.PARTIAL]: 3,
  [CapabilityState.DEFERRED]: 4,
  [CapabilityState.STALE]: 5,
  [CapabilityState.PENDING]: 6,
  [CapabilityState.READY]: 7,
  [CapabilityState.NOT_APPLICABLE]: 8,
};

export function selectCapabilityProgressRows(
  matrix: CapabilityMatrix | undefined,
  capability: CapabilityKind,
  selectedDataSourceId?: string,
): SourceCapability[] {
  return (matrix?.sources ?? [])
    .filter(
      (row) =>
        row.capability === capability &&
        (row.activeAttempt || (row.state !== CapabilityState.READY && row.state !== CapabilityState.NOT_APPLICABLE)),
    )
    .map((row) =>
      row.activeAttempt
        ? {
            ...row,
            state: row.activeAttempt.state,
            progress: row.activeAttempt.progress,
            detail: row.activeAttempt.detail,
          }
        : row,
    )
    .sort((left, right) => {
      if (left.dataSourceId === selectedDataSourceId) return -1;
      if (right.dataSourceId === selectedDataSourceId) return 1;
      return (
        statePriority[left.state] - statePriority[right.state] || left.dataSourceId.localeCompare(right.dataSourceId)
      );
    });
}
