import { create } from '@bufbuild/protobuf';
import i18n from '@/i18n';
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { MdRaidEvidencePanel } from '@/features/infrastructure/components/MdRaidEvidencePanel';
import { LinuxMdRaidArraySchema } from '@/gen/proto/meow/analysis/v1/cluster_pb';

const translate = i18n.getFixedT('zh-CN');

describe('MdRaidEvidencePanel', () => {
  it('renders the empty state', () => {
    render(<MdRaidEvidencePanel arrays={[]} t={translate} onImport={() => undefined} />);
    expect(screen.getByText(translate('infrastructure.workspace.mdraid.empty'))).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: translate('infrastructure.workspace.mdraid.import') }),
    ).toBeInTheDocument();
  });

  it('opens the RAID import entry', () => {
    let imported = 0;
    const onImport = () => {
      imported += 1;
    };
    render(<MdRaidEvidencePanel arrays={[]} t={translate} onImport={onImport} />);

    screen.getByRole('button', { name: translate('infrastructure.workspace.mdraid.import') }).click();

    expect(imported).toBe(1);
  });

  it('opens the persisted array file tree', () => {
    let opened = 0;
    const onOpenFiles = () => {
      opened += 1;
    };
    render(
      <MdRaidEvidencePanel
        arrays={[
          create(LinuxMdRaidArraySchema, {
            arrayUuid: 'array-1',
            name: 'md0',
            level: 0,
            layout: 1,
            chunkSectors: 1024,
            raidDisks: 2,
            minDataSizeSectors: 10n,
            capacityMismatch: false,
            filesystem: 'candidate',
            members: [],
          }),
        ]}
        t={translate}
        onOpenFiles={onOpenFiles}
      />,
    );

    screen.getByRole('button', { name: translate('infrastructure.workspace.mdraid.openFiles') }).click();

    expect(opened).toBe(1);
  });

  it('renders array members and capacity mismatch', () => {
    render(
      <MdRaidEvidencePanel
        t={translate}
        arrays={[
          create(LinuxMdRaidArraySchema, {
            arrayUuid: 'array-1',
            name: 'mac:0',
            level: 0,
            layout: 1,
            chunkSectors: 1024,
            raidDisks: 2,
            minDataSizeSectors: 10n,
            capacityMismatch: true,
            filesystem: 'candidate',
            members: [
              {
                devNumber: 0,
                vgName: 'root',
                lvName: 'data',
                dataOffsetSectors: 67584n,
                dataSizeSectors: 12n,
                superOffsetSectors: 8n,
              },
              {
                devNumber: 1,
                vgName: 'volum',
                lvName: 'root',
                dataOffsetSectors: 67584n,
                dataSizeSectors: 10n,
                superOffsetSectors: 8n,
              },
            ],
          }),
        ]}
      />,
    );
    expect(screen.getByText('root/data')).toBeInTheDocument();
    expect(screen.getByText('volum/root')).toBeInTheDocument();
    expect(screen.getByText(translate('infrastructure.workspace.mdraid.capacityMismatch'))).toBeInTheDocument();
    expect(
      screen.getByText(translate('infrastructure.workspace.mdraid.filesystemStatus.candidate')),
    ).toBeInTheDocument();
  });

  it('renders sector offsets above the safe integer limit without rounding', () => {
    const offset = 9_007_199_254_740_993n;
    render(
      <MdRaidEvidencePanel
        t={translate}
        arrays={[
          create(LinuxMdRaidArraySchema, {
            arrayUuid: 'array-large',
            name: 'md-large',
            chunkSectors: 1024,
            raidDisks: 1,
            filesystem: 'candidate',
            members: [
              {
                devNumber: 0,
                vgName: 'root',
                lvName: 'data',
                dataOffsetSectors: offset,
                dataSizeSectors: 12n,
                superOffsetSectors: 8n,
              },
            ],
          }),
        ]}
      />,
    );
    expect(
      screen.getByText(`${translate('infrastructure.workspace.mdraid.dataOffset')}: ${offset}`),
    ).toBeInTheDocument();
    expect(screen.getByText(`${translate('infrastructure.workspace.mdraid.dataSize')}: 6.0 KB`)).toBeInTheDocument();
  });
});
