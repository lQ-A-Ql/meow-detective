import { describe, expect, it } from 'vitest';
import { create } from '@bufbuild/protobuf';
import { CapabilityKind, CapabilityState, CapabilityMatrixSchema } from '@/gen/proto/meow/capability/v1/capability_pb';
import { capabilityStateFor, findSourceCapability, isSourceCapabilityEligible } from '@/features/capability/gating';

function matrix(state: CapabilityState, source = 'source') {
  return create(CapabilityMatrixSchema, {
    sources: [{ dataSourceId: source, capability: CapabilityKind.CATALOG, state, revision: 1n }],
  });
}

describe('source capability access', () => {
  it('requires a matching source and catalog row', () => {
    expect(isSourceCapabilityEligible(undefined, 'source', CapabilityKind.CATALOG)).toBe(false);
    expect(isSourceCapabilityEligible(create(CapabilityMatrixSchema), 'source', CapabilityKind.CATALOG)).toBe(false);
    expect(isSourceCapabilityEligible(matrix(CapabilityState.READY, 'other'), 'source', CapabilityKind.CATALOG)).toBe(
      false,
    );
    expect(isSourceCapabilityEligible(matrix(CapabilityState.READY), 'source', CapabilityKind.SEARCH)).toBe(false);
  });

  it('admits exactly the catalog ready and partial states', () => {
    for (const state of [
      CapabilityState.PENDING,
      CapabilityState.QUEUED,
      CapabilityState.RUNNING,
      CapabilityState.READY,
      CapabilityState.PARTIAL,
      CapabilityState.DEFERRED,
      CapabilityState.FAILED,
      CapabilityState.STALE,
      CapabilityState.CANCELLED,
      CapabilityState.NOT_APPLICABLE,
    ]) {
      expect(isSourceCapabilityEligible(matrix(state), 'source', CapabilityKind.CATALOG)).toBe(
        state === CapabilityState.READY || state === CapabilityState.PARTIAL,
      );
    }
  });

  it('returns the exact generated row without changing its revision', () => {
    const value = matrix(CapabilityState.READY);
    value.sources[0].revision = 9_007_199_254_740_993n;
    expect(findSourceCapability(value, 'source', CapabilityKind.CATALOG)).toBe(value.sources[0]);
    expect(capabilityStateFor(value, 'source', CapabilityKind.CATALOG)).toBe(CapabilityState.READY);
    expect(findSourceCapability(value, 'source', CapabilityKind.CATALOG)?.revision).toBe(9_007_199_254_740_993n);
  });
});
