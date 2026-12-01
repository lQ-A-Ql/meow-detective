import { describe, expect, it } from 'vitest';
import { selectCapabilityProgressRows } from '@/features/capability/capability-progress-model';
import type { SourceCapability } from '@/types/models';

function row(state: SourceCapability['state'], extra: Partial<SourceCapability> = {}): SourceCapability {
  return {
    dataSourceId: 'source-1',
    capability: 'artifacts',
    state,
    revision: 1,
    derived: false,
    updatedAt: '2026-11-20T00:00:00Z',
    ...extra,
  };
}

describe('selectCapabilityProgressRows', () => {
  it('keeps every non-ready source so parallel derivations remain distinguishable', () => {
    const rows = selectCapabilityProgressRows(
      {
        sources: [
          row('running', { dataSourceId: 'source-a', progress: { done: 4, total: 10 } }),
          row('running', { dataSourceId: 'source-b', progress: { done: 2 } }),
          row('ready', { dataSourceId: 'source-c' }),
        ],
      },
      'artifacts',
    );
    expect(rows.map((entry) => entry.dataSourceId)).toEqual(['source-a', 'source-b']);
  });

  it('ignores a ready row so complete results render no progress row', () => {
    expect(selectCapabilityProgressRows({ sources: [row('ready')] }, 'artifacts')).toEqual([]);
  });

  it('sorts active work before partial and deferred work', () => {
    const rows = selectCapabilityProgressRows(
      {
        sources: [
          row('deferred', { dataSourceId: 'deferred' }),
          row('partial', { dataSourceId: 'partial' }),
          row('running', { dataSourceId: 'running' }),
        ],
      },
      'artifacts',
    );
    expect(rows.map((entry) => entry.state)).toEqual(['running', 'partial', 'deferred']);
  });

  it('only considers the artifacts capability kind', () => {
    expect(
      selectCapabilityProgressRows(
        { sources: [{ ...row('partial'), capability: 'timeline' }, row('ready')] },
        'artifacts',
      ),
    ).toEqual([]);
  });

  it('returns no rows when the matrix is absent', () => {
    expect(selectCapabilityProgressRows(undefined, 'artifacts')).toEqual([]);
  });
});
