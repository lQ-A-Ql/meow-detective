import type { CapabilityKind, CapabilityMatrix, CapabilityState, SourceCapability } from '@/types/models';

const statePriority: Record<CapabilityState, number> = {
  failed: 0,
  cancelled: 1,
  running: 2,
  queued: 2,
  partial: 3,
  deferred: 4,
  stale: 5,
  pending: 6,
  ready: 7,
  notApplicable: 8,
};

export function selectCapabilityProgressRows(
  matrix: CapabilityMatrix | undefined,
  capability: CapabilityKind,
  selectedDataSourceId?: string,
): SourceCapability[] {
  return (matrix?.sources ?? [])
    .filter((row) => row.capability === capability && row.state !== 'ready' && row.state !== 'notApplicable')
    .sort((left, right) => {
      if (left.dataSourceId === selectedDataSourceId) return -1;
      if (right.dataSourceId === selectedDataSourceId) return 1;
      return (
        statePriority[left.state] - statePriority[right.state] || left.dataSourceId.localeCompare(right.dataSourceId)
      );
    });
}
