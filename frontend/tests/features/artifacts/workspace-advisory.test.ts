import { describe, expect, it } from 'vitest';
import { create, type MessageInitShape } from '@bufbuild/protobuf';
import { selectCapabilityProgressRows } from '@/features/capability/capability-progress-model';
import {
  CapabilityKind,
  CapabilityState,
  CapabilityMatrixSchema,
  SourceCapabilitySchema,
} from '@/gen/proto/meow/capability/v1/capability_pb';

function row(state: CapabilityState, extra: MessageInitShape<typeof SourceCapabilitySchema> = {}) {
  return create(SourceCapabilitySchema, {
    dataSourceId: 'source-1',
    capability: CapabilityKind.ARTIFACTS,
    state,
    revision: 1n,
    derived: false,
    updatedAt: '2026-11-20T00:00:00Z',
    ...extra,
  });
}

describe('selectCapabilityProgressRows', () => {
  it('keeps every non-ready source so parallel derivations remain distinguishable', () => {
    const rows = selectCapabilityProgressRows(
      create(CapabilityMatrixSchema, {
        sources: [
          row(CapabilityState.RUNNING, { dataSourceId: 'source-a', progress: { done: 4n, total: 10n } }),
          row(CapabilityState.RUNNING, { dataSourceId: 'source-b', progress: { done: 2n } }),
          row(CapabilityState.READY, { dataSourceId: 'source-c' }),
        ],
      }),
      CapabilityKind.ARTIFACTS,
    );
    expect(rows.map((entry) => entry.dataSourceId)).toEqual(['source-a', 'source-b']);
  });

  it('ignores a ready row so complete results render no progress row', () => {
    expect(
      selectCapabilityProgressRows(
        create(CapabilityMatrixSchema, { sources: [row(CapabilityState.READY)] }),
        CapabilityKind.ARTIFACTS,
      ),
    ).toEqual([]);
  });

  it('shows an active rebuild while retaining the previous ready result', () => {
    const [visible] = selectCapabilityProgressRows(
      create(CapabilityMatrixSchema, {
        sources: [
          row(CapabilityState.READY, {
            activeAttempt: { runId: 'run', attemptId: 'attempt', state: CapabilityState.RUNNING },
          }),
        ],
      }),
      CapabilityKind.ARTIFACTS,
    );
    expect(visible.state).toBe(CapabilityState.READY);
    expect(visible.activeAttempt?.state).toBe(CapabilityState.RUNNING);
  });

  it('sorts active work before partial and deferred work', () => {
    const rows = selectCapabilityProgressRows(
      create(CapabilityMatrixSchema, {
        sources: [
          row(CapabilityState.DEFERRED, { dataSourceId: 'deferred' }),
          row(CapabilityState.PARTIAL, { dataSourceId: 'partial' }),
          row(CapabilityState.RUNNING, { dataSourceId: 'running' }),
        ],
      }),
      CapabilityKind.ARTIFACTS,
    );
    expect(rows.map((entry) => entry.state)).toEqual([
      CapabilityState.RUNNING,
      CapabilityState.PARTIAL,
      CapabilityState.DEFERRED,
    ]);
  });

  it('only considers the artifacts capability kind', () => {
    expect(
      selectCapabilityProgressRows(
        create(CapabilityMatrixSchema, {
          sources: [row(CapabilityState.PARTIAL, { capability: CapabilityKind.TIMELINE }), row(CapabilityState.READY)],
        }),
        CapabilityKind.ARTIFACTS,
      ),
    ).toEqual([]);
  });

  it('returns no rows when the matrix is absent', () => {
    expect(selectCapabilityProgressRows(undefined, CapabilityKind.ARTIFACTS)).toEqual([]);
  });
});
