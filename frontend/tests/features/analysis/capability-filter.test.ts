import { describe, expect, it } from 'vitest';
import { selectAnalysisCandidates } from '@/features/analysis/capability-filter';
import type { CapabilityMatrix, DataSourceSummary } from '@/types/models';
import { create } from '@bufbuild/protobuf';
import {
  CapabilityKind,
  CapabilityState,
  CapabilityMatrixSchema,
  SourceCapabilitySchema,
} from '@/gen/proto/meow/capability/v1/capability_pb';

function source(id: string, overrides: Partial<DataSourceSummary> = {}): DataSourceSummary {
  return {
    id,
    name: id,
    kind: 'e01',
    sourcePath: `E:\\${id}.E01`,
    importedAt: '2026-11-19T00:00:00Z',
    platform: 'windows',
    importState: 'ready',
    warnings: [],
    partitions: [],
    linuxRootMounts: [],
    ...overrides,
  };
}

function matrix(rows: Array<{ source: string; capability: 'catalog' | 'artifacts'; state: string }>): CapabilityMatrix {
  return create(CapabilityMatrixSchema, {
    sources: rows.map((row, index) => ({
      dataSourceId: row.source,
      capability: CapabilityKind[row.capability.toUpperCase() as keyof typeof CapabilityKind],
      state: CapabilityState[row.state.toUpperCase() as keyof typeof CapabilityState],
      revision: BigInt(index + 1),
      derived: false,
      updatedAt: '2026-11-19T00:00:00Z',
    })),
  });
}

describe('selectAnalysisCandidates', () => {
  it('passes a readable prior receipt while rebuilding, but never passes a stale receipt', () => {
    const data = [source('a')];
    const m = matrix([{ source: 'a', capability: 'catalog', state: 'ready' }]);
    const artifact = create(SourceCapabilitySchema, {
      dataSourceId: 'a',
      capability: CapabilityKind.ARTIFACTS,
      state: CapabilityState.READY,
      resultReceipt: { id: 'prior' },
      activeAttempt: { runId: 'run', attemptId: 'attempt', state: CapabilityState.RUNNING },
    });
    m.sources.push(artifact);

    expect(selectAnalysisCandidates(data, m)[0]?.result?.id).toBe('prior');
    artifact.state = CapabilityState.STALE;
    expect(selectAnalysisCandidates(data, m)[0]?.result).toBeUndefined();
  });

  it('admits a catalog-ready source while artifacts are still running (existing results stay viewable)', () => {
    const data = [source('a', { importState: 'ready' })];
    const m = matrix([
      { source: 'a', capability: 'catalog', state: 'ready' },
      { source: 'a', capability: 'artifacts', state: 'running' },
    ]);
    expect(selectAnalysisCandidates(data, m).map((s) => s.id)).toEqual(['a']);
  });

  it('also admits catalog-partial sources and never blocks on a partial artifacts row', () => {
    const data = [source('a', { importState: 'importing' })];
    const m = matrix([
      { source: 'a', capability: 'catalog', state: 'partial' },
      { source: 'a', capability: 'artifacts', state: 'partial' },
    ]);
    expect(selectAnalysisCandidates(data, m).map((s) => s.id)).toEqual(['a']);
  });

  it('excludes a catalog-pending source even when artifacts are already ready', () => {
    const data = [source('a', { importState: 'ready' })];
    const m = matrix([
      { source: 'a', capability: 'catalog', state: 'pending' },
      { source: 'a', capability: 'artifacts', state: 'ready' },
    ]);
    expect(selectAnalysisCandidates(data, m)).toEqual([]);
  });

  it('requires an explicit catalog capability even when importState is ready', () => {
    const data = [source('ready-one'), source('importing-one', { importState: 'importing' })];
    expect(selectAnalysisCandidates(data, undefined)).toEqual([]);
    expect(selectAnalysisCandidates(data, matrix([]))).toEqual([]);
  });

  it('rejects unsupported platforms regardless of matrix state', () => {
    const data = [source('mac', { platform: 'macos' as never, importState: 'ready' })];
    const m = matrix([{ source: 'mac', capability: 'catalog', state: 'ready' }]);
    expect(selectAnalysisCandidates(data, m)).toEqual([]);
  });
});
