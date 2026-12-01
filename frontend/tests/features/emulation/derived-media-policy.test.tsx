import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { derivedBootPolicy } from '@/features/emulation/derived-boot-policy';
import { EmulationMediaPlanPanel } from '@/features/emulation/components/EmulationMediaPlanPanel';
import type { EmulationPreflight } from '@/types/models';

const preflight: EmulationPreflight = {
  dataSourceId: 'lv',
  installs: [],
  recommendedBootRoute: 'directSystem',
  mediaPlan: {
    media: [{ dataSourceId: 'pv', name: 'System disk', kind: 'raw', sourceRevision: 1, logicalBytes: 1048576 }],
    firmware: 'efi',
    bootDataSourceId: 'pv',
    blockers: [],
  },
};

describe('derived media launch assessment', () => {
  it('requires complete boot evidence for a composed source', () => {
    expect(derivedBootPolicy(preflight, false).allowed).toBe(true);
    expect(
      derivedBootPolicy({ ...preflight, mediaPlan: { ...preflight.mediaPlan!, blockers: ['no-boot-media'] } }, false)
        .allowed,
    ).toBe(false);
  });

  it('shows the actual boot member and missing prerequisite', () => {
    render(<EmulationMediaPlanPanel plan={{ ...preflight.mediaPlan!, blockers: ['no-boot-media'] }} />);
    expect(screen.getByText('System disk')).toBeInTheDocument();
    expect(screen.getByText('EFI 启动介质')).toBeInTheDocument();
    expect(screen.getByText('父介质中缺少可用的启动结构。')).toBeInTheDocument();
  });
});
