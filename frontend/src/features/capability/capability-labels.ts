import { CapabilityKind, CapabilityState } from '@/types/models';

export const CAPABILITY_NAMES: Record<CapabilityKind, string> = {
  [CapabilityKind.UNSPECIFIED]: 'unknown',
  [CapabilityKind.CATALOG]: 'catalog',
  [CapabilityKind.SEARCH]: 'search',
  [CapabilityKind.TIMELINE]: 'timeline',
  [CapabilityKind.GRAPH]: 'graph',
  [CapabilityKind.PLATFORM_FACTS]: 'platformFacts',
  [CapabilityKind.ARTIFACTS]: 'artifacts',
};

export const CAPABILITY_STATE_NAMES: Record<CapabilityState, string> = {
  [CapabilityState.UNSPECIFIED]: 'unknown',
  [CapabilityState.PENDING]: 'pending',
  [CapabilityState.QUEUED]: 'queued',
  [CapabilityState.RUNNING]: 'running',
  [CapabilityState.READY]: 'ready',
  [CapabilityState.PARTIAL]: 'partial',
  [CapabilityState.DEFERRED]: 'deferred',
  [CapabilityState.FAILED]: 'failed',
  [CapabilityState.STALE]: 'stale',
  [CapabilityState.CANCELLED]: 'cancelled',
  [CapabilityState.NOT_APPLICABLE]: 'notApplicable',
};
