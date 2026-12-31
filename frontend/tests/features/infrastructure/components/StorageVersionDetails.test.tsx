import { create } from '@bufbuild/protobuf';
import { act, fireEvent, render, renderHook, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { ComponentProps } from 'react';
import { StorageVersionDetails as Details } from '@/features/infrastructure/components/StorageVersionDetails';
import { useProtectionGroups } from '@/features/infrastructure/model/use-protection-groups';
import { StorageObjectSchema } from '@/gen/proto/meow/infrastructure/v1/graph_pb';
import i18n from '@/i18n';

function StorageVersionDetails(props: Omit<ComponentProps<typeof Details>, 'protection'>) {
  const protection = useProtectionGroups(props.item);
  return <Details {...props} protection={protection} />;
}

describe('StorageVersionDetails', () => {
  it('starts each selected version on its first protection page', () => {
    const first = create(StorageObjectSchema, {
      versionId: 'first',
      protection: Array.from({ length: 17 }, (_, pg) => ({ pg })),
    });
    const second = create(StorageObjectSchema, { versionId: 'second', protection: [{ pg: 42 }] });
    const { result, rerender } = renderHook(useProtectionGroups, { initialProps: first });
    act(() => result.current.next!());
    expect(result.current.page[0].pg).toBe(16);
    rerender(second);
    expect(result.current.page[0].pg).toBe(42);
    expect(result.current.previous).toBeUndefined();
    rerender(first);
    expect(result.current.page[0].pg).toBe(0);
  });

  it('shows a shared root independently of read availability and preserves large byte positions', () => {
    const item = create(StorageObjectSchema, {
      kind: 'md_raid',
      state: 'published',
      versionId: 'array-v1',
      faultStatus: 'DEGRADED',
      faultReasons: ['SHARED_PHYSICAL_ROOT', 'FAULT_DOMAIN_UNPROVEN'],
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
    expect(screen.getByText(i18n.t('storageWorkspace.degraded'))).toBeInTheDocument();
    expect(screen.getByText(i18n.t('storageWorkspace.unproven'))).toBeInTheDocument();
    expect(screen.getByText(i18n.t('storageWorkspace.unknownRange'))).toBeInTheDocument();
    expect(screen.getByText(i18n.t('storageWorkspace.roles.lv', { id: 'vol-2' }))).toBeInTheDocument();
    expect(screen.getByText('1027')).toBeInTheDocument();
    expect(screen.getByText(/9007199254740993/)).toBeInTheDocument();
    expect(screen.getByText(i18n.t('infrastructure.states.published'))).toBeInTheDocument();
  });

  it('shows shared placement and affected media for the selected protection group page', () => {
    const item = create(StorageObjectSchema, {
      kind: 'ceph_rbd',
      state: 'published',
      faultStatus: 'DEGRADED',
      protection: Array.from({ length: 17 }, (_, pg) => ({
        layout: 'crush:3',
        pg,
        epoch: 25n,
        slots: [1n, 2n],
        available: pg === 16 ? 2 : 0,
        required: 1,
        placementLevel: 'rack',
        placementDomains: ['a', 'a'],
        sharedPlacement: ['a'],
        lostOnFailure: pg === 16 ? ['disk'] : [],
      })),
    });
    render(
      <StorageVersionDetails
        item={item}
        names={new Map([['disk', 'Shared disk']])}
        available={() => false}
        traceSource={() => expect.unreachable()}
      />,
    );
    expect(screen.queryByText('Shared disk')).toBeNull();
    expect(screen.getAllByText(i18n.t('storageWorkspace.insufficient'))).toHaveLength(16);
    fireEvent.click(screen.getByRole('button', { name: i18n.t('storageWorkspace.nextGroups') }));
    expect(screen.getByText('Shared disk')).toBeInTheDocument();
    expect(screen.queryByText(i18n.t('storageWorkspace.insufficient'))).toBeNull();
    expect(screen.getByText('a, a')).toBeInTheDocument();
    expect(screen.getByText(i18n.t('storageWorkspace.sharedPlacement'))).toBeInTheDocument();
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
