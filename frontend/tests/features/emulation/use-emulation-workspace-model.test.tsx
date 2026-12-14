import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';
import { createElement, type ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  useEmulationWorkspaceModel,
  type EmulationWorkspaceModel,
} from '@/features/emulation/use-emulation-workspace-model';
import { CAPABILITY_MATRIX_QUERY_KEY } from '@/features/capability/hooks';
import type { DataSourceSummary } from '@/types/models';
import { create } from '@bufbuild/protobuf';
import { CapabilityMatrixSchema, CapabilityKind, CapabilityState } from '@/gen/proto/meow/capability/v1/capability_pb';
import {
  OptionsSchema,
  NetworkMode,
  SessionState,
  BootRoute,
  InstallPlatform,
  FsVolumeState,
  OsdataCleanupState,
  LinuxBypassMethod,
  LinuxBypassStatus,
  LinuxBypassBlocker,
  LinuxBypassResultSchema,
} from '@/gen/proto/meow/emulation/v1/emulation_pb';

const mocks = vi.hoisted(() => ({
  currentCase: vi.fn(),
  dataSources: vi.fn(),
  listSessions: vi.fn(),
  preflight: vi.fn(),
  bypassAccounts: vi.fn(),
  linuxAccounts: vi.fn(),
  applyBypass: vi.fn(),
  applyLinuxBypass: vi.fn(),
  inspectBypass: vi.fn(),
  cleanupOsdata: vi.fn(),
  installEfiFallback: vi.fn(),
  repairFsJournals: vi.fn(),
  prepare: vi.fn(),
  launch: vi.fn(),
  release: vi.fn(),
  openDialog: vi.fn(),
}));

vi.mock('@/lib/query/case-session', () => ({
  useCurrentCase: mocks.currentCase,
  useDataSources: mocks.dataSources,
}));

vi.mock('@/lib/api/emulation', () => ({
  getEmulationPreflight: mocks.preflight,
  getEmulationBypassAccounts: mocks.bypassAccounts,
  getEmulationLinuxAccounts: mocks.linuxAccounts,
  applyEmulationBypass: mocks.applyBypass,
  applyEmulationLinuxBypass: mocks.applyLinuxBypass,
  inspectEmulationLinuxBypass: mocks.inspectBypass,
  cleanupEmulationOsdata: mocks.cleanupOsdata,
  installEmulationEfiFallback: mocks.installEfiFallback,
  repairEmulationFsJournals: mocks.repairFsJournals,
  listEmulationSessions: mocks.listSessions,
  prepareEmulation: mocks.prepare,
  launchEmulation: mocks.launch,
  releaseEmulation: mocks.release,
}));

vi.mock('@/lib/platform/dialog', () => ({
  openDialog: mocks.openDialog,
  singleDialogPath: (value: unknown) => (typeof value === 'string' ? value : null),
}));

function queryResult(data: unknown) {
  return {
    data,
    error: null,
    isFetching: false,
    isLoading: false,
    isSuccess: true,
    refetch: vi.fn().mockResolvedValue({ data }),
  };
}

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  const sources: DataSourceSummary[] = mocks.dataSources().data;
  client.setQueryData(
    [...CAPABILITY_MATRIX_QUERY_KEY, 'case-1'],
    create(CapabilityMatrixSchema, {
      sources: sources.map((source) => ({
        dataSourceId: source.id,
        capability: CapabilityKind.CATALOG,
        state: CapabilityState.READY,
        revision: 1n,
        derived: false,
        updatedAt: source.importedAt,
      })),
    }),
  );
  return function Wrapper({ children }: { children: ReactNode }) {
    return createElement(QueryClientProvider, { client }, children);
  };
}

describe('useEmulationWorkspaceModel', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.currentCase.mockReturnValue(queryResult({ id: 'case-1', name: '仿真案件' }));
    mocks.dataSources.mockReturnValue(
      queryResult([
        {
          id: 'source-1',
          name: '早起王的PC镜像',
          kind: 'e01',
          platform: 'windows',
          importState: 'ready',
          sourcePath: 'E:\\evidence.E01',
          importedAt: '2026-08-06T00:00:00Z',
          partitions: [],
        },
      ]),
    );
    mocks.listSessions.mockResolvedValue([]);
    mocks.preflight.mockResolvedValue({
      dataSourceId: 'source-1',
      installs: [],
      recommendedBootRoute: BootRoute.DIRECT_SYSTEM,
    });
    mocks.bypassAccounts.mockResolvedValue([]);
    mocks.linuxAccounts.mockResolvedValue([]);
    mocks.prepare.mockResolvedValue({ sessionId: 'emulation-1' });
    mocks.launch.mockResolvedValue({ sessionId: 'emulation-1', state: SessionState.RUNNING });
    mocks.release.mockResolvedValue({ sessionId: 'emulation-1', state: SessionState.RELEASED });
    mocks.repairFsJournals.mockResolvedValue({
      sessionId: 'emulation-1',
      dataSourceId: 'source-1',
      items: [
        {
          partitionIndex: 2,
          initialState: FsVolumeState.DIRTY,
          state: FsVolumeState.CLEAN,
          repaired: true,
          logBytes: 10_485_760n,
        },
      ],
    });
  });

  it('admits a ready imported source without persisted hash state', async () => {
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });

    await waitFor(() => expect(result.current.selectedSourceId).toBe('source-1'));
    await waitFor(() => expect(result.current.canStart).toBe(true));
    expect(result.current.metrics.sourceCount).toBe(1);
    expect(result.current.selectedSource?.id).toBe('source-1');
  });

  it('owns direct-boot confirmation and sends explicit authorization after approval', async () => {
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.canStart).toBe(true));

    await act(async () => result.current.start());
    expect(result.current.directBootConfirmationOpen).toBe(true);
    await act(async () => result.current.confirmDirectBoot?.());

    expect(mocks.prepare).toHaveBeenCalledWith({
      caseId: 'case-1',
      dataSourceId: 'source-1',
      recoveryIsoPath: undefined,
      allowDirectBoot: true,
      options: create(OptionsSchema, { networkMode: NetworkMode.OFF, processorCount: 2, memoryMib: 4096 }),
    });
    expect(mocks.launch).toHaveBeenCalledWith('case-1', 'emulation-1');
  });

  it('explains a direct volume layout and prevents emulation admission', async () => {
    mocks.preflight.mockResolvedValue({
      dataSourceId: 'source-1',
      installs: [],
      recommendedBootRoute: BootRoute.RECOVERY_MEDIA,
      directVolume: {
        bytesPerSector: 512,
        logicalMediaBytes: 2_000_396_321_280n,
        declaredVolumeBytes: 275_402_194_432n,
        verifiedExtentBytes: 275_402_194_944n,
        volumeSerial: '4482D035A65A1162',
      },
    });
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.sourceLayoutHint).toBeTruthy());
    expect(result.current.canStart).toBe(false);
    expect(mocks.prepare).not.toHaveBeenCalled();
    expect(mocks.launch).not.toHaveBeenCalled();
    mocks.openDialog.mockResolvedValue('C:\\Tools\\recovery.iso');
    await act(async () => result.current.pickRecoveryIso());
    await waitFor(() => expect(result.current.canStart).toBe(true));
  });

  it('owns the selected PE path and launches it without direct-boot confirmation', async () => {
    const confirm = vi.spyOn(window, 'confirm');
    mocks.openDialog.mockResolvedValue('C:\\Tools\\WinPE.iso');
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.selectedSourceId).toBe('source-1'));

    await act(async () => result.current.pickRecoveryIso());
    expect(result.current.recoveryIsoPath).toBe('C:\\Tools\\WinPE.iso');
    await act(async () => result.current.start());

    expect(confirm).not.toHaveBeenCalled();
    expect(mocks.prepare).toHaveBeenCalledWith({
      caseId: 'case-1',
      dataSourceId: 'source-1',
      recoveryIsoPath: 'C:\\Tools\\WinPE.iso',
      allowDirectBoot: false,
      options: create(OptionsSchema, { networkMode: NetworkMode.OFF, processorCount: 2, memoryMib: 4096 }),
    });
  });

  it('does not prepare a session when direct boot is declined', async () => {
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.selectedSourceId).toBe('source-1'));

    await act(async () => result.current.start());
    await act(async () => result.current.cancelDirectBoot?.());

    expect(mocks.prepare).not.toHaveBeenCalled();
    expect(mocks.launch).not.toHaveBeenCalled();
  });

  it('blocks session creation until the selected source preflight completes', async () => {
    mocks.preflight.mockReturnValue(new Promise(() => undefined));
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.selectedSourceId).toBe('source-1'));

    expect(result.current.preflightLoading).toBe(true);
    expect(result.current.canStart).toBe(false);
    await act(async () => {
      await result.current.start();
      await expect(result.current.confirmDirectBoot!()).rejects.toThrow('镜像预检尚未成功完成');
    });
    expect(mocks.prepare).not.toHaveBeenCalled();
  });

  it('surfaces preflight failure and keeps launch disabled', async () => {
    mocks.preflight.mockRejectedValue(new Error('xfs preflight failed'));
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.error).toBe('xfs preflight failed'));

    expect(result.current.canStart).toBe(false);
    expect(mocks.prepare).not.toHaveBeenCalled();
  });

  it('releases the prepared session when OSDATA cleanup is refused', async () => {
    mocks.preflight.mockResolvedValue({
      dataSourceId: 'source-1',
      installs: [
        {
          partitionIndex: 2,
          osdataPresent: true,
          osdataEmpty: false,
          samPresent: false,
          utilmanBypassAvailable: false,
        },
      ],
      recommendedBootRoute: BootRoute.RECOVERY_MEDIA,
    });
    mocks.cleanupOsdata.mockResolvedValue({ sessionId: 'emulation-1', state: OsdataCleanupState.REFUSED_NON_EMPTY });
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.selectedSourceId).toBe('source-1'));
    await waitFor(() => expect(result.current.osdataCleanupPartitions).toEqual([2]));

    await act(async () => {
      await result.current.start();
      await expect(result.current.confirmDirectBoot!()).rejects.toThrow();
    });

    expect(mocks.cleanupOsdata).toHaveBeenCalledWith({ caseId: 'case-1', sessionId: 'emulation-1', partitionIndex: 2 });
    expect(mocks.release).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.launch).not.toHaveBeenCalled();
  });

  it('resets the OSDATA cleanup opt-in when the selected source changes', async () => {
    mocks.dataSources.mockReturnValue(
      queryResult([
        {
          id: 'source-1',
          name: '早起王的PC镜像',
          kind: 'e01',
          platform: 'windows',
          importState: 'ready',
          sourcePath: 'E:\\evidence.E01',
          importedAt: '2026-08-06T00:00:00Z',
          partitions: [],
        },
        {
          id: 'source-2',
          name: '第二镜像',
          kind: 'raw',
          platform: 'windows',
          importState: 'ready',
          sourcePath: 'E:\\second.dd',
          importedAt: '2026-08-06T00:00:00Z',
          partitions: [],
        },
      ]),
    );
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.selectedSourceId).toBe('source-1'));

    act(() => result.current.toggleCleanupOsdata());
    expect(result.current.cleanupOsdata).toBe(false);
    act(() => result.current.selectSource('source-2'));

    await waitFor(() => expect(result.current.cleanupOsdata).toBe(true));
  });

  function useLinuxEfiSource(bootRiskNotes: string[] = ['no-efi-fallback']) {
    mocks.dataSources.mockReturnValue(
      queryResult([
        {
          id: 'source-1',
          name: 'Kali 镜像',
          kind: 'e01',
          platform: 'linux',
          importState: 'ready',
          sourcePath: 'E:\\kali.E01',
          importedAt: '2026-08-06T00:00:00Z',
          partitions: [],
        },
      ]),
    );
    mocks.preflight.mockResolvedValue({
      dataSourceId: 'source-1',
      installs: [
        {
          partitionIndex: 2,
          platform: InstallPlatform.LINUX,
          osdataPresent: false,
          samPresent: false,
          utilmanBypassAvailable: false,
          bootRiskNotes,
        },
      ],
      recommendedBootRoute: BootRoute.DIRECT_SYSTEM,
    });
  }

  it('installs the EFI fallback after prepare and before launch when the linux source needs it', async () => {
    useLinuxEfiSource();
    mocks.installEfiFallback.mockResolvedValue({
      sessionId: 'emulation-1',
      espPartitionIndex: 1,
      strategy: 'grub',
      alreadyPresent: false,
    });
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.selectedSourceId).toBe('source-1'));
    await waitFor(() => expect(result.current.needsEfiFallback).toBe(true));
    expect(result.current.installEfiFallback).toBe(true);

    await act(async () => {
      await result.current.start();
      await result.current.confirmDirectBoot!();
    });

    expect(mocks.installEfiFallback).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.installEfiFallback.mock.invocationCallOrder[0]).toBeGreaterThan(
      mocks.prepare.mock.invocationCallOrder[0]!,
    );
    expect(mocks.installEfiFallback.mock.invocationCallOrder[0]).toBeLessThan(
      mocks.launch.mock.invocationCallOrder[0]!,
    );
  });

  it('skips the EFI fallback install when the investigator unchecks it', async () => {
    useLinuxEfiSource();
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.needsEfiFallback).toBe(true));

    act(() => result.current.toggleInstallEfiFallback());
    expect(result.current.installEfiFallback).toBe(false);
    await act(async () => {
      await result.current.start();
      await result.current.confirmDirectBoot!();
    });

    expect(mocks.installEfiFallback).not.toHaveBeenCalled();
    expect(mocks.launch).toHaveBeenCalledWith('case-1', 'emulation-1');
  });

  it('repairs dirty XFS logs after prepare and before launch', async () => {
    useLinuxEfiSource(['xfs-log-dirty']);
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.needsFsRepair).toBe(true));
    expect(result.current.repairFilesystems).toBe(true);

    await act(async () => {
      await result.current.start();
      await result.current.confirmDirectBoot!();
    });

    expect(mocks.repairFsJournals).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.repairFsJournals.mock.invocationCallOrder[0]).toBeGreaterThan(
      mocks.prepare.mock.invocationCallOrder[0]!,
    );
    expect(mocks.repairFsJournals.mock.invocationCallOrder[0]).toBeLessThan(mocks.launch.mock.invocationCallOrder[0]!);
  });

  it('repairs dirty ext4 journals after prepare and before launch', async () => {
    useLinuxEfiSource(['ext4-journal-dirty']);
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.needsFsRepair).toBe(true));

    await act(async () => {
      await result.current.start();
      await result.current.confirmDirectBoot!();
    });

    expect(mocks.repairFsJournals).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.repairFsJournals.mock.invocationCallOrder[0]).toBeGreaterThan(
      mocks.prepare.mock.invocationCallOrder[0]!,
    );
    expect(mocks.repairFsJournals.mock.invocationCallOrder[0]).toBeLessThan(mocks.launch.mock.invocationCallOrder[0]!);
  });

  it('requires a resolved Linux account after a bypass partition is selected', async () => {
    useLinuxEfiSource([]);
    mocks.linuxAccounts.mockResolvedValue([{ username: 'root', hasPassword: true, locked: false }]);
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.canStart).toBe(true));

    act(() => result.current.selectBypassPartition(2));
    await waitFor(() => expect(result.current.linuxAccounts).toHaveLength(1));
    expect(result.current.canStart).toBe(false);

    act(() => result.current.selectLinuxUsername('root'));
    await waitFor(() => expect(result.current.canStart).toBe(true));
  });

  it('allows the investigator to skip the XFS log repair', async () => {
    useLinuxEfiSource(['xfs-log-dirty']);
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.needsFsRepair).toBe(true));

    act(() => result.current.toggleRepairFilesystems());
    await act(async () => {
      await result.current.start();
      await result.current.confirmDirectBoot!();
    });

    expect(mocks.repairFsJournals).not.toHaveBeenCalled();
    expect(mocks.launch).toHaveBeenCalledWith('case-1', 'emulation-1');
  });

  it('releases the prepared session when an XFS volume is unsupported', async () => {
    useLinuxEfiSource(['xfs-log-dirty']);
    mocks.repairFsJournals.mockResolvedValue({
      sessionId: 'emulation-1',
      dataSourceId: 'source-1',
      items: [
        {
          partitionIndex: 2,
          initialState: FsVolumeState.UNSUPPORTED,
          state: FsVolumeState.UNSUPPORTED,
          repaired: false,
          logBytes: 10_485_760n,
        },
      ],
    });
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.needsFsRepair).toBe(true));

    await act(async () => {
      await result.current.start();
      await expect(result.current.confirmDirectBoot!()).rejects.toThrow();
    });

    expect(mocks.release).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.launch).not.toHaveBeenCalled();
  });

  it('does not install the EFI fallback for windows sources even when the note appears', async () => {
    mocks.preflight.mockResolvedValue({
      dataSourceId: 'source-1',
      installs: [
        {
          partitionIndex: 2,
          osdataPresent: false,
          samPresent: true,
          utilmanBypassAvailable: true,
          bootRiskNotes: ['no-efi-fallback'],
        },
      ],
      recommendedBootRoute: BootRoute.DIRECT_SYSTEM,
    });
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.needsEfiFallback).toBe(true));

    await act(async () => {
      await result.current.start();
      await result.current.confirmDirectBoot!();
    });

    expect(mocks.installEfiFallback).not.toHaveBeenCalled();
    expect(mocks.launch).toHaveBeenCalledWith('case-1', 'emulation-1');
  });

  it('releases the prepared session when the EFI fallback install fails', async () => {
    useLinuxEfiSource();
    mocks.installEfiFallback.mockRejectedValue(new Error('esp write failed'));
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.needsEfiFallback).toBe(true));

    await act(async () => {
      await result.current.start();
      await expect(result.current.confirmDirectBoot!()).rejects.toThrow('esp write failed');
    });

    expect(mocks.installEfiFallback).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.release).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.launch).not.toHaveBeenCalled();
  });

  it('exposes the linux accounts query failure as a display message', async () => {
    useLinuxEfiSource();
    mocks.linuxAccounts.mockRejectedValue(new Error('linux accounts unsupported'));
    const { result } = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.needsEfiFallback).toBe(true));
    expect(result.current.linuxAccountsError).toBeUndefined();

    act(() => result.current.selectBypassPartition(2));

    await waitFor(() => expect(result.current.linuxAccountsError).toBe('linux accounts unsupported'));
  });

  function useLinuxBypassSelectionFixture() {
    useLinuxEfiSource([]);
    mocks.linuxAccounts.mockResolvedValue([{ username: 'root', hasPassword: true, locked: false }]);
    mocks.inspectBypass.mockResolvedValue({
      sessionId: 'emulation-1',
      dataSourceId: 'source-1',
      partitionIndex: 2,
      filesystem: 'xfs',
      volumeReflinkEnabled: true,
      targetInodeReflink: true,
      logClean: false,
      recommendedMethod: LinuxBypassMethod.NONE,
      blockers: [LinuxBypassBlocker.SHARED_EXTENTS],
    });
  }

  const unavailableResult = create(LinuxBypassResultSchema, {
    sessionId: 'emulation-1',
    dataSourceId: 'source-1',
    partitionIndex: 2,
    username: 'root',
    passwordSet: false,
    alreadyConfigured: false,
    status: LinuxBypassStatus.UNAVAILABLE,
    method: LinuxBypassMethod.NONE,
    reason: LinuxBypassBlocker.SHARED_EXTENTS,
  });

  async function selectLinuxBypass(hook: { result: { current: EmulationWorkspaceModel } }) {
    await waitFor(() => expect(hook.result.current.canStart).toBe(true));
    act(() => hook.result.current.selectBypassPartition(2));
    await waitFor(() => expect(hook.result.current.linuxAccounts).toHaveLength(1));
    act(() => hook.result.current.selectLinuxUsername('root'));
    await waitFor(() => expect(hook.result.current.canStart).toBe(true));
  }

  it('keeps the prepared session when the Linux bypass is unavailable and does not launch', async () => {
    useLinuxBypassSelectionFixture();
    mocks.applyLinuxBypass.mockResolvedValue(unavailableResult);
    const hook = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await selectLinuxBypass(hook);

    await act(async () => {
      await hook.result.current.start();
      await hook.result.current.confirmDirectBoot!();
    });

    expect(mocks.inspectBypass).toHaveBeenCalledWith({ caseId: 'case-1', sessionId: 'emulation-1', partitionIndex: 2 });
    expect(mocks.applyLinuxBypass).toHaveBeenCalledWith({
      caseId: 'case-1',
      sessionId: 'emulation-1',
      partitionIndex: 2,
      username: 'root',
    });
    expect(mocks.release).not.toHaveBeenCalled();
    expect(mocks.launch).not.toHaveBeenCalled();
    expect(hook.result.current.linuxBypassOutcome?.result.status).toBe(LinuxBypassStatus.UNAVAILABLE);
    expect(hook.result.current.linuxBypassOutcome?.result.reason).toBe(LinuxBypassBlocker.SHARED_EXTENTS);
  });

  it('launches without bypass through the kept prepared session', async () => {
    useLinuxBypassSelectionFixture();
    mocks.applyLinuxBypass.mockResolvedValue(unavailableResult);
    const hook = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await selectLinuxBypass(hook);
    await act(async () => {
      await hook.result.current.start();
      await hook.result.current.confirmDirectBoot!();
    });

    await act(async () => hook.result.current.launchWithoutBypass());

    expect(mocks.launch).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.release).not.toHaveBeenCalled();
    expect(hook.result.current.linuxBypassOutcome).toBeUndefined();
  });

  it('releases the prepared session from an unavailable bypass outcome', async () => {
    useLinuxBypassSelectionFixture();
    mocks.applyLinuxBypass.mockResolvedValue(unavailableResult);
    const hook = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await selectLinuxBypass(hook);
    await act(async () => {
      await hook.result.current.start();
      await hook.result.current.confirmDirectBoot!();
    });
    expect(mocks.applyLinuxBypass).toHaveBeenCalledTimes(1);

    await act(async () => hook.result.current.releasePreparedBypassSession());

    expect(mocks.applyLinuxBypass).toHaveBeenCalledTimes(1);
    expect(mocks.release).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.launch).not.toHaveBeenCalled();
    expect(hook.result.current.linuxBypassOutcome).toBeUndefined();
  });

  it('releases the prepared session only on the poisoned overlay error', async () => {
    useLinuxBypassSelectionFixture();
    mocks.applyLinuxBypass.mockRejectedValue({
      code: 'LINUX_BYPASS_OVERLAY_POISONED',
      message: 'overlay poisoned',
      category: 'internal',
      recoverable: false,
    });
    const hook = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await selectLinuxBypass(hook);

    await act(async () => {
      await hook.result.current.start();
      await expect(hook.result.current.confirmDirectBoot!()).rejects.toThrow('overlay poisoned');
    });

    expect(mocks.release).toHaveBeenCalledWith('case-1', 'emulation-1');
    expect(mocks.launch).not.toHaveBeenCalled();
  });

  it('keeps the prepared session on an ordinary bypass failure', async () => {
    useLinuxBypassSelectionFixture();
    mocks.applyLinuxBypass.mockRejectedValue(new Error('generic bypass failure'));
    const hook = renderHook(() => useEmulationWorkspaceModel(), { wrapper: createWrapper() });
    await selectLinuxBypass(hook);

    await act(async () => {
      await hook.result.current.start();
      await expect(hook.result.current.confirmDirectBoot!()).rejects.toThrow('generic bypass failure');
    });

    expect(mocks.release).not.toHaveBeenCalled();
    expect(mocks.launch).not.toHaveBeenCalled();
    expect(hook.result.current.error).toBe('generic bypass failure');
  });
});
