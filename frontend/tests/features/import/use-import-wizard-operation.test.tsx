import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { eventBus } from '@/lib/events/bus';
import { useImportWizardModel } from '@/features/import/use-import-wizard-model';
import type { ImportDataSourceDialogProps } from '@/features/import/types';

function setup() {
  const onImport = vi.fn();
  const initial: ImportDataSourceDialogProps = {
    open: true,
    onOpenChange: vi.fn(),
    onImport,
    importPending: false,
    pickSourcePath: vi.fn().mockResolvedValue(undefined),
    pickDirectoryPath: vi.fn().mockResolvedValue(undefined),
  };
  const hook = renderHook((props: ImportDataSourceDialogProps) => useImportWizardModel(props), {
    initialProps: initial,
  });
  act(() => hook.result.current.setPath(' D:/evidence/disk.raw '));
  return { ...hook, initial, onImport };
}
afterEach(cleanup);

describe('import wizard operation lifetime', () => {
  it('keeps the same operation identity across repeated submit attempts and navigation', () => {
    const wizard = setup();
    act(() => wizard.result.current.handleImport());
    const first = wizard.onImport.mock.calls[0][0];
    expect(first.clientRequestKey).toEqual(expect.any(String));
    expect(first.clientRequestKey).not.toBe('');
    expect(first.sourcePath).toBe('D:/evidence/disk.raw');
    act(() => wizard.result.current.goBack());
    act(() => wizard.result.current.handleImport());
    expect(wizard.onImport.mock.calls[1][0]).toEqual(first);
  });

  it('starts another operation when a wizard is closed and reopened for the same source', () => {
    const wizard = setup();
    act(() => wizard.result.current.handleImport());
    const firstKey = wizard.onImport.mock.calls[0][0].clientRequestKey;
    act(() => wizard.result.current.handleOpenChange(false));
    wizard.rerender({ ...wizard.initial, open: false });
    wizard.rerender({ ...wizard.initial, open: true });
    act(() => wizard.result.current.setPath('D:/evidence/disk.raw'));
    act(() => wizard.result.current.handleImport());
    expect(wizard.onImport.mock.calls[1][0].clientRequestKey).not.toBe(firstKey);
  });

  it.each(['path', 'profile', 'platform', 'sourceKind'] as const)('rotates the key when %s changes', (field) => {
    const wizard = setup();
    act(() => wizard.result.current.handleImport());
    const firstKey = wizard.onImport.mock.calls[0][0].clientRequestKey;
    act(() => {
      if (field === 'path') wizard.result.current.setPath('D:/evidence/other.raw');
      if (field === 'profile') wizard.result.current.setName('another profile');
      if (field === 'platform') {
        wizard.result.current.selectPlatform('linux');
      }
      if (field === 'sourceKind') {
        wizard.result.current.selectSource('localDisk');
      }
    });
    if (field === 'platform' || field === 'sourceKind') {
      act(() => wizard.result.current.setPath('D:/evidence/disk.raw'));
    }
    act(() => wizard.result.current.handleImport());
    expect(wizard.onImport.mock.calls[1][0].clientRequestKey).not.toBe(firstKey);
  });

  it('rotates an explicit wizard key on case A to B to A and same-case reopen events, not ordinary renders', () => {
    const wizard = setup();
    const submit = () => {
      act(() => wizard.result.current.handleImport());
      return wizard.onImport.mock.calls[wizard.onImport.mock.calls.length - 1]?.[0].clientRequestKey;
    };
    const first = submit();
    wizard.rerender({ ...wizard.initial });
    expect(submit()).toBe(first);
    let sequence = 0;
    const opened = (caseId: string) => {
      act(() =>
        eventBus.publishEvent({
          eventId: String(++sequence),
          topic: 'case-opened',
          ts: '2026-12-16T00:00:00Z',
          payload: { caseId },
        }),
      );
    };
    opened('case-b');
    const second = submit();
    expect(second).not.toBe(first);
    opened('case-a');
    const returned = submit();
    expect(returned).not.toBe(first);
    expect(returned).not.toBe(second);
    opened('case-a');
    expect(submit()).not.toBe(returned);
  });

  it('does not reuse a submitted key after an input changes and then changes back', () => {
    const wizard = setup();
    act(() => wizard.result.current.handleImport());
    const firstKey = wizard.onImport.mock.calls[0][0].clientRequestKey;
    act(() => wizard.result.current.setPath('D:/evidence/other.raw'));
    act(() => wizard.result.current.setPath('D:/evidence/disk.raw'));
    act(() => wizard.result.current.handleImport());
    expect(wizard.onImport.mock.calls[1][0].clientRequestKey).not.toBe(firstKey);
  });
});
