import { create } from '@bufbuild/protobuf';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { StorageVersionDetails } from '@/features/infrastructure/components/StorageVersionDetails';
import { StorageObjectSchema } from '@/gen/proto/meow/infrastructure/v1/graph_pb';
import i18n from '@/i18n';

describe('StorageVersionDetails', () => {
  it('shows a shared root independently of read availability and preserves large byte positions', () => {
    const item = create(StorageObjectSchema, {
      kind: 'md_raid',
      state: 'published',
      versionId: 'array-v1',
      sharedRoots: ['a'],
      members: [
        { sourceId: 'lv1', revision: 7n, slot: 0n, start: 9007199254740993n, length: 1024n, rootIds: ['a'] },
        { sourceId: 'lv2', slot: 1n, role: 'lv:vol-2', nativeVersion: '1027', rootIds: ['a'] },
      ],
    });
    const selected: [string, bigint][] = [];
    render(
      <StorageVersionDetails
        item={item}
        names={new Map([['a', 'Disk A']])}
        available={(id, revision) => id === 'lv1' && revision === 7n}
        traceSource={(id, revision) => selected.push([id, revision])}
      />,
    );
    fireEvent.click(screen.getByRole('button', { name: i18n.t('storageTrace.title') }));
    expect(selected).toEqual([['lv1', 7n]]);
    expect(screen.getByText(i18n.t('storageWorkspace.shared', { names: 'Disk A' }))).toBeInTheDocument();
    expect(screen.getByText(i18n.t('storageWorkspace.unknownRange'))).toBeInTheDocument();
    expect(screen.getByText(i18n.t('storageWorkspace.roles.lv', { id: 'vol-2' }))).toBeInTheDocument();
    expect(screen.getByText('1027')).toBeInTheDocument();
    expect(screen.getByText(/9007199254740993/)).toBeInTheDocument();
    expect(screen.getByText(i18n.t('infrastructure.states.published'))).toBeInTheDocument();
  });

  it('keeps evidence and missing slots available for an unpublished candidate', () => {
    const item = create(StorageObjectSchema, {
      kind: 'md_raid',
      state: 'missing',
      versionId: 'array-v2',
      missingSlots: [1n, 3n],
      evidenceIds: ['receipt-a'],
    });
    render(
      <StorageVersionDetails
        item={item}
        names={new Map()}
        available={() => false}
        traceSource={() => expect.unreachable()}
      />,
    );
    expect(screen.queryByRole('button', { name: i18n.t('storageTrace.title') })).toBeNull();
    expect(screen.getByText('1, 3')).toBeInTheDocument();
    expect(screen.getByText('receipt-a')).toBeInTheDocument();
    expect(screen.getByText(i18n.t('storageWorkspace.unproven'))).toBeInTheDocument();
  });
});
