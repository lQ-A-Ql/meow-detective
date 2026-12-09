import { CapabilityState, type CapabilityKind, type CapabilityMatrix, type SourceCapability } from '@/types/models';

/**
 * States that let an investigator open the catalog (browse/search/emulation).
 * `partial` shows only committed partitions/rows but stays navigable.
 */
export const CATALOG_OPEN_STATES: ReadonlySet<CapabilityState> = new Set([
  CapabilityState.READY,
  CapabilityState.PARTIAL,
]);

/** States that mean a capability task is currently making progress. */
export const ACTIVE_CAPABILITY_STATES: ReadonlySet<CapabilityState> = new Set([
  CapabilityState.QUEUED,
  CapabilityState.RUNNING,
]);

/** Find a single capability row for a source; undefined when the matrix has no row. */
export function findSourceCapability(
  matrix: CapabilityMatrix | undefined,
  dataSourceId: string,
  capability: CapabilityKind,
): SourceCapability | undefined {
  return matrix?.sources.find((row) => row.dataSourceId === dataSourceId && row.capability === capability);
}

/** Read the capability state for a source without throwing on a missing row. */
export function capabilityStateFor(
  matrix: CapabilityMatrix | undefined,
  dataSourceId: string,
  capability: CapabilityKind,
): CapabilityState | undefined {
  return findSourceCapability(matrix, dataSourceId, capability)?.state;
}

/** Admit a source only when its current capability row allows the operation. */
export function isSourceCapabilityEligible(
  matrix: CapabilityMatrix | undefined,
  dataSourceId: string,
  capability: CapabilityKind,
  allowStates: ReadonlySet<CapabilityState> = CATALOG_OPEN_STATES,
): boolean {
  const row = findSourceCapability(matrix, dataSourceId, capability);
  return row !== undefined && allowStates.has(row.state);
}

export function isCapabilityActive(state: CapabilityState | undefined): boolean {
  return state !== undefined && ACTIVE_CAPABILITY_STATES.has(state);
}

export function isCapabilityPartial(state: CapabilityState | undefined): boolean {
  return state === CapabilityState.PARTIAL;
}

export function isCapabilityDeferred(state: CapabilityState | undefined): boolean {
  return state === CapabilityState.DEFERRED;
}

export function isCapabilityFailed(state: CapabilityState | undefined): boolean {
  return state === CapabilityState.FAILED;
}
