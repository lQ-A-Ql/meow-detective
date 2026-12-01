import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { CapabilityProgressPanel } from '@/features/capability/components/CapabilityProgressPanel';
import type { DataSourceSummary, SourceCapability } from '@/types/models';

const sources: DataSourceSummary[] = [
  {
    id: 'root-a',
    name: 'Evidence A',
    kind: 'raw',
    sourcePath: 'a.raw',
    importedAt: '2026-12-01T00:00:00Z',
    platform: 'linux',
  },
  {
    id: 'derived-a',
    name: 'LVM root',
    kind: 'lvm_logical_volume',
    sourcePath: 'lvm.json',
    importedAt: '2026-12-01T00:00:00Z',
    platform: 'linux',
    derivation: {
      relationKind: 'lvm_logical_volume',
      parents: [{ dataSourceId: 'root-a', name: 'Evidence A', kind: 'raw', revision: 1 }],
    },
  },
];

const rows: SourceCapability[] = [
  {
    dataSourceId: 'derived-a',
    capability: 'artifacts',
    state: 'running',
    revision: 1,
    progress: { done: 42, total: 100, phase: 'linuxArtifacts' },
    derived: false,
    updatedAt: '2026-12-01T00:00:00Z',
  },
  {
    dataSourceId: 'root-a',
    capability: 'artifacts',
    state: 'failed',
    revision: 1,
    progress: { done: 3 },
    errorCode: 'EXTRACTION_FAILED',
    derived: false,
    updatedAt: '2026-12-01T00:00:00Z',
  },
];

describe('CapabilityProgressPanel', () => {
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
