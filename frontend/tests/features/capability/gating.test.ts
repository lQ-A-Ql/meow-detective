import { describe, expect, it } from 'vitest';
import { capabilityStateFor, findSourceCapability, isSourceCapabilityEligible } from '@/features/capability/gating';
import type { CapabilityMatrix, SourceCapability } from '@/types/models';

function row(
  dataSourceId: string,
  capability: SourceCapability['capability'],
  state: SourceCapability['state'],
  extra: Partial<SourceCapability> = {},
): SourceCapability {
  return {
    dataSourceId,
    capability,
    state,
    revision: 1,
    derived: false,
    updatedAt: '2026-11-19T00:00:00Z',
    ...extra,
  };
}

function matrix(rows: SourceCapability[]): CapabilityMatrix {
  return { sources: rows };
}

describe('isSourceCapabilityEligible', () => {
  it('requires the capability matrix', () => {
    expect(isSourceCapabilityEligible(undefined, 'source-1', 'catalog')).toBe(false);
  });

  it('rejects a source missing from the capability matrix', () => {
    const m = matrix([row('source-other', 'catalog', 'ready')]);
    expect(isSourceCapabilityEligible(m, 'source-1', 'catalog')).toBe(false);
  });

  it('rejects an empty capability matrix', () => {
    expect(isSourceCapabilityEligible(matrix([]), 'source-1', 'catalog')).toBe(false);
  });

  it('rejects a pending capability', () => {
    const m = matrix([row('source-1', 'catalog', 'pending')]);
    expect(isSourceCapabilityEligible(m, 'source-1', 'catalog')).toBe(false);
  });

  it('admits catalog ready and partial, rejects failed/deferred/pending', () => {
    const ready = matrix([row('s-ready', 'catalog', 'ready')]);
    const partial = matrix([row('s-partial', 'catalog', 'partial')]);
    const failed = matrix([row('s-failed', 'catalog', 'failed')]);
    const deferred = matrix([row('s-deferred', 'catalog', 'deferred')]);
    expect(isSourceCapabilityEligible(ready, 's-ready', 'catalog')).toBe(true);
    expect(isSourceCapabilityEligible(partial, 's-partial', 'catalog')).toBe(true);
    expect(isSourceCapabilityEligible(failed, 's-failed', 'catalog')).toBe(false);
    expect(isSourceCapabilityEligible(deferred, 's-deferred', 'catalog')).toBe(false);
  });

  it('scopes the lookup to the requested capability kind', () => {
    const m = matrix([row('source-1', 'search', 'ready'), row('source-1', 'catalog', 'pending')]);
    expect(findSourceCapability(m, 'source-1', 'catalog')?.state).toBe('pending');
    expect(capabilityStateFor(m, 'source-1', 'search')).toBe('ready');
  });
});
