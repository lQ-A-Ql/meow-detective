import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { CapabilityProgressPanel } from '@/features/capability/components/CapabilityProgressPanel';
import type { DataSourceSummary, SourceCapability } from '@/types/models';
import { create } from '@bufbuild/protobuf';
import {
  CapabilityAttemptSchema,
  CapabilityKind,
  CapabilityState,
  SourceCapabilitySchema,
} from '@/gen/proto/meow/capability/v1/capability_pb';

const sources: DataSourceSummary[] = [
  {
    id: 'root-a',
    name: 'Evidence A',
    kind: 'raw',
    sourcePath: 'a.raw',
    importedAt: '2026-12-01T00:00:00Z',
    platform: 'linux',
    warnings: [],
    partitions: [],
    linuxRootMounts: [],
  },
  {
    id: 'derived-a',
    name: 'LVM root',
    kind: 'lvm_logical_volume',
    sourcePath: 'lvm.json',
    importedAt: '2026-12-01T00:00:00Z',
    platform: 'linux',
    warnings: [],
    partitions: [],
    linuxRootMounts: [],
    derivation: {
      relationKind: 'lvm_logical_volume',
      parents: [{ dataSourceId: 'root-a', name: 'Evidence A', kind: 'raw', revision: 1n }],
    },
  },
];

const rows: SourceCapability[] = [
  create(SourceCapabilitySchema, {
    dataSourceId: 'derived-a',
    capability: CapabilityKind.ARTIFACTS,
    state: CapabilityState.RUNNING,
    revision: 1n,
    progress: { done: 42n, total: 100n, phase: 'linuxArtifacts' },
    derived: false,
    updatedAt: '2026-12-01T00:00:00Z',
  }),
  create(SourceCapabilitySchema, {
    dataSourceId: 'root-a',
    capability: CapabilityKind.ARTIFACTS,
    state: CapabilityState.FAILED,
    revision: 1n,
    progress: { done: 3n },
    errorCode: 'EXTRACTION_FAILED',
    derived: false,
    updatedAt: '2026-12-01T00:00:00Z',
  }),
];

describe('CapabilityProgressPanel', () => {
  it('reports stale publication separately from the active retry and hides prior progress', () => {
    const stale = create(SourceCapabilitySchema, {
      ...rows[0],
      state: CapabilityState.STALE,
      activeAttempt: create(CapabilityAttemptSchema, {
        runId: 'run',
        attemptId: 'try',
        state: CapabilityState.QUEUED,
      }),
    });
    render(<CapabilityProgressPanel rows={[stale]} sources={sources} onAction={vi.fn()} />);

    expect(screen.getByText('上次结果已失效')).toBeInTheDocument();
    expect(screen.queryByText('42 / 100')).not.toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });

  it('shows each derived source, indeterminate progress, and a source-specific retry', () => {
    const onAction = vi.fn();
    render(<CapabilityProgressPanel rows={rows} sources={sources} action="retry" onAction={onAction} />);

    expect(screen.getByText('LVM root')).toBeInTheDocument();
    expect(screen.getByText('归属：Evidence A')).toBeInTheDocument();
    expect(screen.getByText('42 / 100')).toBeInTheDocument();
    expect(screen.getByText('已处理 3')).toBeInTheDocument();
    expect(screen.getByText('EXTRACTION_FAILED')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '重试' }));
    expect(onAction).toHaveBeenCalledWith('root-a');
  });
});
