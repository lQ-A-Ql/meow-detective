import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { AnalysisProgressDrawer } from '@/features/analysis/components/AnalysisProgressDrawer';
import type { DataSourceSummary } from '@/types/models';

const linuxSource: DataSourceSummary = {
  id: 'ds-linux',
  name: 'Linux Server',
  kind: 'e01',
  sourcePath: 'E:/cases/linux.E01',
  importedAt: '2026-06-01T00:00:00Z',
  importState: 'ready',
  platform: 'linux',
  warnings: [],
  partitions: [],
  linuxRootMounts: [],
};

describe('AnalysisProgressDrawer', () => {
  it('stays out of the drawer until the selected source has extraction activity', () => {
    render(<AnalysisProgressDrawer source={linuxSource} extractionRunning={false} progress={[]} />);

    expect(screen.queryByTestId('analysis-progress-drawer')).toBeNull();
  });

  it('shows the selected source progress and extraction counts', () => {
    render(
      <AnalysisProgressDrawer
        source={linuxSource}
        extractionRunning={false}
        progress={[
          {
            label: 'Linux 日志提取',
            status: 'success',
            scannedCount: 456n,
            artifactCount: 123n,
            timelineEventCount: 12n,
            warnings: [],
            totalCandidateCount: 456n,
            processedCandidateCount: 456n,
            structuredCandidateCount: 123n,
            unsupportedCandidateCount: 0n,
            textFallbackCandidateCount: 0n,
            warningCandidateCount: 0n,
            checkpointHitCount: 0n,
          },
        ]}
      />,
    );

    const drawer = screen.getByTestId('analysis-progress-drawer');
    expect(drawer.textContent).toContain('数据源提取进度');
    expect(drawer.textContent).toContain('Linux Server');
    expect(drawer.textContent).toContain('Linux 日志提取');
    expect(drawer.textContent).toContain('artifacts=123');
    expect(drawer.textContent).not.toContain('注册表提取');
  });
});
