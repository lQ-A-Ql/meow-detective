import { createElement } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { create } from '@bufbuild/protobuf';
import { CaseSummarySchema } from '@/gen/proto/meow/cases/v1/lifecycle_pb';
import { SourceCaptureRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';
import type { DataSourceSummary, DeletedFileRecovery, DeletedRecoveryPage } from '@/types/models';
import { useDeletedRecoveryModel } from '@/features/recovery/hooks';

const mocks = vi.hoisted(() => ({
  listDeletedRecoveries: vi.fn(),
  runDeletedRecovery: vi.fn(),
  readDeletedRecoveryRange: vi.fn(),
  exportDeletedRecovery: vi.fn(),
  saveDialog: vi.fn(),
  toastSuccess: vi.fn(),
  toastError: vi.fn(),
}));

vi.mock('@/lib/api/recovery', () => ({
  listDeletedRecoveries: mocks.listDeletedRecoveries,
  runDeletedRecovery: mocks.runDeletedRecovery,
  readDeletedRecoveryRange: mocks.readDeletedRecoveryRange,
  exportDeletedRecovery: mocks.exportDeletedRecovery,
}));

vi.mock('@/lib/platform/dialog', () => ({
  saveDialog: mocks.saveDialog,
}));

vi.mock('sonner', () => ({
  toast: {
    success: mocks.toastSuccess,
    error: mocks.toastError,
  },
}));

const recoveryId = `recovery:${'a'.repeat(64)}`;

const source: DataSourceSummary = {
  id: 'source-linux',
  name: 'Linux evidence',
  kind: 'e01',
  sourcePath: 'D:/evidence/linux.E01',
  importedAt: '2026-07-21T00:00:00Z',
  platform: 'linux',
  importState: 'ready',
  capture: create(SourceCaptureRefSchema, {
    source: { caseId: 'case-1', sourceId: 'source-linux', revision: 9_007_199_254_740_993n },
    acquisitionId: 'linux-capture',
  }),
  warnings: [],
  linuxRootMounts: [],
  partitions: [
    {
      index: 1,
      name: 'boot',
      kindLabel: 'NTFS',
      status: 'ready',
      offset: 0n,
      length: 1024n,
      filesystem: 'ntfs',
    },
    {
      index: 2,
      name: 'root',
      kindLabel: 'XFS',
      status: 'ready',
      offset: 1024n,
      length: 1024n * 1024n,
      filesystem: 'xfs',
    },
    {
      index: 3,
      name: 'snapshots',
      kindLabel: 'Btrfs',
      status: 'ready',
      offset: 2048n * 1024n,
      length: 1024n * 1024n,
      filesystem: 'btrfs',
    },
  ],
};

const windowsSource: DataSourceSummary = {
  ...source,
  id: 'source-windows',
  name: 'Windows evidence',
  platform: 'windows',
  capture: create(SourceCaptureRefSchema, {
    source: { caseId: 'case-1', sourceId: 'source-windows', revision: 9_007_199_254_740_994n },
    acquisitionId: 'windows-capture',
  }),
};

function recovery(overrides: Partial<DeletedFileRecovery> = {}): DeletedFileRecovery {
  return {
    id: recoveryId,
    dataSourceId: source.id,
    partitionIndex: 2,
    filesystemType: 'ext4',
    inode: '42',
    originalPath: '/tmp/deleted.bin',
    entryType: 'file',
    declaredSize: 4n,
    recoverableBytes: 4n,
    completeness: 'partial',
    allocationState: 'free',
    recoveryMethod: 'ext4_jbd2_deleted_inode',
    confidence: 0.9,
    provenanceRanges: [
      {
        ordinal: 1,
        rangeRole: 'content',
        sourceKind: 'filesystem',
        logicalOffset: 0n,
        sourceOffset: 4096n,
        length: 4n,
        allocationState: 'free',
        sha256: 'b'.repeat(64),
      },
    ],
    warnings: [],
    ...overrides,
  };
}

function recoveryPage(recoveries: DeletedFileRecovery[]): DeletedRecoveryPage {
  return {
    scan: {
      id: 'scan-1',
      dataSourceId: source.id,
      partitionIndex: 2,
      filesystemType: 'xfs',
      parserVersion: 'xfs-log-v2',
      logKind: 'internal_log',
      snapshotIdentitySha256: 'c'.repeat(64),
      state: 'complete',
      transactionCount: 10n,
      candidateCount: BigInt(recoveries.length),
      warnings: [],
      startedAt: '2026-07-21T00:00:00Z',
      completedAt: '2026-07-21T00:00:01Z',
      issues: [],
    },
    recoveries,
    offset: 0n,
    limit: 100,
    total: BigInt(recoveries.length),
  };
}

function createWrapper() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity }, mutations: { retry: false } },
  });
  queryClient.setQueryData(['case', 'current'], create(CaseSummarySchema, { id: 'case-1' }));
  return function Wrapper({ children }: { children: React.ReactNode }) {
    return createElement(QueryClientProvider, { client: queryClient }, children);
  };
}

describe('useDeletedRecoveryModel', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.saveDialog.mockResolvedValue('D:/exports/deleted.bin');
  });

  it('treats a missing persisted scan as an unscanned state', async () => {
    mocks.listDeletedRecoveries.mockRejectedValue({
      code: 'RECOVERY_SCAN_NOT_FOUND',
      message: 'scan not found',
      category: 'validation',
      recoverable: true,
    });

    const { result } = renderHook(() => useDeletedRecoveryModel(source, true), {
      wrapper: createWrapper(),
    });

    await waitFor(() => expect(result.current.state).toBe('unscanned'));
    expect(result.current.error).toBeUndefined();
    expect(result.current.partitions.map((partition) => partition.index)).toEqual([2, 3]);
  });

  it('queries only the selected source-local NTFS/EXT4/XFS partition', async () => {
    mocks.listDeletedRecoveries.mockResolvedValue(recoveryPage([]));

    const { result } = renderHook(() => useDeletedRecoveryModel(source, true), {
      wrapper: createWrapper(),
    });

    await waitFor(() => expect(result.current.state).toBe('ready'));
    expect(mocks.listDeletedRecoveries).toHaveBeenCalledWith('case-1', source.id, 2, 0n, 100);
    expect(result.current.pngCarving?.supported).toBe(true);
    expect(result.current.zipCarving?.supported).toBe(true);
  });

  it('selects NTFS and excludes Linux filesystems for a Windows source', async () => {
    mocks.listDeletedRecoveries.mockResolvedValue(recoveryPage([]));

    const { result } = renderHook(() => useDeletedRecoveryModel(windowsSource, true), {
      wrapper: createWrapper(),
    });

    await waitFor(() => expect(result.current.state).toBe('ready'));
    expect(result.current.partitions.map((partition) => partition.index)).toEqual([1]);
    expect(mocks.listDeletedRecoveries).toHaveBeenCalledWith('case-1', windowsSource.id, 1, 0n, 100);
  });

  it('reads bytes through the verified recovery range API', async () => {
    const item = recovery();
    mocks.listDeletedRecoveries.mockResolvedValue(recoveryPage([item]));
    mocks.readDeletedRecoveryRange.mockResolvedValue({
      recoveryId,
      offset: 0n,
      data: new Uint8Array([0, 65, 66, 67]),
      bytesRead: 4,
      declaredSize: 4n,
      eof: true,
      verifiedRangeOrdinals: [1],
    });
    const { result } = renderHook(() => useDeletedRecoveryModel(source, true), {
      wrapper: createWrapper(),
    });
    await waitFor(() => expect(result.current.state).toBe('ready'));

    act(() => result.current.selectRecovery(recoveryId));
    await waitFor(() => expect(result.current.selectedRangeOrdinal).toBe(1));
    act(() => result.current.readSelectedRange());

    await waitFor(() => expect(result.current.preview?.bytes).toEqual(new Uint8Array([0, 65, 66, 67])));
    expect(mocks.readDeletedRecoveryRange).toHaveBeenCalledWith('case-1', source.id, recoveryId, 0n, 4);
  });

  it('exports only complete candidates through the platform save adapter', async () => {
    const item = recovery({ completeness: 'complete' });
    mocks.listDeletedRecoveries.mockResolvedValue(recoveryPage([item]));
    mocks.exportDeletedRecovery.mockResolvedValue({
      recoveryId,
      bytesWritten: 4n,
      sha256: 'd'.repeat(64),
    });
    const { result } = renderHook(() => useDeletedRecoveryModel(source, true), {
      wrapper: createWrapper(),
    });
    await waitFor(() => expect(result.current.state).toBe('ready'));

    act(() => result.current.selectRecovery(recoveryId));
    act(() => result.current.exportSelected());

    await waitFor(() => expect(mocks.exportDeletedRecovery).toHaveBeenCalledTimes(1));
    expect(mocks.saveDialog).toHaveBeenCalledWith({ defaultPath: 'deleted.bin' });
    expect(mocks.exportDeletedRecovery).toHaveBeenCalledWith(
      'case-1',
      source.id,
      recoveryId,
      'D:/exports/deleted.bin',
      false,
    );
  });

  it('runs a scan against the selected source partition', async () => {
    mocks.listDeletedRecoveries
      .mockRejectedValueOnce({
        code: 'RECOVERY_SCAN_NOT_FOUND',
        message: 'scan not found',
      })
      .mockResolvedValue(recoveryPage([]));
    mocks.runDeletedRecovery.mockResolvedValue({
      dataSourceId: source.id,
      scans: [],
      failures: [],
    });
    const { result } = renderHook(() => useDeletedRecoveryModel(source, true), {
      wrapper: createWrapper(),
    });
    await waitFor(() => expect(result.current.state).toBe('unscanned'));

    act(() => result.current.runScan());

    await waitFor(() => expect(mocks.runDeletedRecovery).toHaveBeenCalledWith('case-1', source.id, 2));
    await waitFor(() => expect(result.current.state).toBe('ready'));
  });
});
