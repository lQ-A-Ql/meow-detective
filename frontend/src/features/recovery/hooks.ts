import { useEffect, useMemo, useRef, useState } from 'react';
import { usePngCarvingModel, useZipCarvingModel } from '@/features/carving/hooks';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { useCurrentCase } from '@/features/case/hooks';
import {
  exportDeletedRecovery,
  listDeletedRecoveries,
  readDeletedRecoveryRange,
  runDeletedRecovery,
  searchDeletedRecoveriesByHash,
} from '@/lib/api/files';
import { errorMessage, isApiErrorDto } from '@/lib/errors';
import { saveDialog } from '@/lib/platform/dialog';
import i18n from '@/i18n';
import type {
  DataSourcePartition,
  DataSourceSummary,
  DeletedFileRecovery,
  RecoveryProvenanceRange,
} from '@/types/models';
import type { DeletedRecoveryPreviewWindow, DeletedRecoveryViewModel, DeletedRecoveryViewState } from './types';

const PAGE_SIZE = 100;
const MAX_READ_LENGTH = 1024 * 1024;

function isSupportedPartition(partition: DataSourcePartition, platform: DataSourceSummary['platform']) {
  const filesystem = partition.filesystem?.trim().toLowerCase();
  return platform === 'windows' ? filesystem === 'ntfs' : filesystem === 'ext4' || filesystem === 'xfs';
}

function isMissingScan(error: unknown) {
  return isApiErrorDto(error) && error.code === 'RECOVERY_SCAN_NOT_FOUND';
}

function isValidRecoveryHash(value: string) {
  return /^(?:[0-9a-f]{32}|[0-9a-f]{40}|[0-9a-f]{64})$/.test(value);
}

function recoveredFileName(recovery: DeletedFileRecovery) {
  const normalizedPath = recovery.originalPath?.replace(/\\/g, '/');
  const name = normalizedPath?.split('/').filter(Boolean).at(-1);
  return name || `recovered-inode-${recovery.inode}`;
}

function verifiedContentRanges(recovery?: DeletedFileRecovery) {
  if (!recovery) {
    return [];
  }
  return recovery.provenanceRanges.filter(
    (range) =>
      range.rangeRole === 'content' && range.length > 0n && range.allocationState === 'free' && Boolean(range.sha256),
  );
}

export function useDeletedRecoveryModel(
  source: DataSourceSummary | undefined,
  enabled: boolean,
): DeletedRecoveryViewModel {
  const currentCase = useCurrentCase();
  const caseId = currentCase.data?.id;
  const caseIdRef = useRef(caseId);
  caseIdRef.current = caseId;
  const pngCarving = usePngCarvingModel(
    currentCase.data?.id,
    source &&
      (source.kind === 'raw' || source.kind === 'e01') &&
      (!source.importState || source.importState === 'ready')
      ? source.id
      : undefined,
    enabled,
  );
  const zipCarving = useZipCarvingModel(
    currentCase.data?.id,
    source &&
      (source.kind === 'raw' || source.kind === 'e01') &&
      (!source.importState || source.importState === 'ready')
      ? source.id
      : undefined,
    enabled,
  );
  const queryClient = useQueryClient();
  const partitions = useMemo(
    () =>
      source?.platform === 'windows' || source?.platform === 'linux'
        ? (source.partitions ?? []).filter((partition) => isSupportedPartition(partition, source.platform))
        : [],
    [source],
  );
  const partitionIdentity = partitions.map((partition) => partition.index).join(',');
  const initialPartitionIndex = partitions[0]?.index;
  const [selectedPartitionIndex, setSelectedPartitionIndex] = useState<number>();
  const [offset, setOffset] = useState(0n);
  const [selectedRecoveryId, setSelectedRecoveryId] = useState<string>();
  const [selectedRangeOrdinal, setSelectedRangeOrdinal] = useState<number>();
  const [preview, setPreview] = useState<DeletedRecoveryPreviewWindow>();
  const [hashQuery, setHashQueryState] = useState('');
  const sourceIdRef = useRef(source?.id);
  sourceIdRef.current = source?.id;
  // A range read that resolves after the investigator selected another recovery (or
  // another range) must not overwrite the preview with unrelated recovered bytes.
  const selectedRecoveryIdRef = useRef(selectedRecoveryId);
  selectedRecoveryIdRef.current = selectedRecoveryId;
  const selectedRangeOrdinalRef = useRef(selectedRangeOrdinal);
  selectedRangeOrdinalRef.current = selectedRangeOrdinal;

  useEffect(() => {
    setSelectedPartitionIndex(initialPartitionIndex);
    setOffset(0n);
    setSelectedRecoveryId(undefined);
    setSelectedRangeOrdinal(undefined);
    setPreview(undefined);
    setHashQueryState('');
  }, [caseId, initialPartitionIndex, partitionIdentity, source?.id]);

  const queryKey = [
    'recovery',
    'deleted',
    currentCase.data?.id ?? null,
    source?.id ?? null,
    selectedPartitionIndex ?? null,
    offset.toString(),
  ] as const;
  const recoveryQuery = useQuery({
    queryKey,
    queryFn: () => {
      if (!caseId || !source?.id || selectedPartitionIndex === undefined) {
        throw new Error('Recovery source context is unavailable');
      }
      return listDeletedRecoveries(caseId, source.id, selectedPartitionIndex, offset, PAGE_SIZE);
    },
    enabled:
      enabled &&
      currentCase.isSuccess &&
      Boolean(currentCase.data) &&
      (source?.platform === 'windows' || source?.platform === 'linux') &&
      selectedPartitionIndex !== undefined,
    retry: false,
  });

  const hashMutation = useMutation({
    mutationFn: ({ caseId, dataSourceId, hash }: { caseId: string; dataSourceId: string; hash: string }) =>
      searchDeletedRecoveriesByHash(caseId, dataSourceId, hash),
    onSuccess: (result, request) => {
      if (request.caseId === caseIdRef.current && request.dataSourceId === sourceIdRef.current) {
        setHashQueryState(result.normalizedHash);
        setSelectedRecoveryId(undefined);
        setSelectedRangeOrdinal(undefined);
        setPreview(undefined);
      }
    },
  });

  const scanMutation = useMutation({
    mutationFn: ({
      caseId,
      dataSourceId,
      partitionIndex,
    }: {
      caseId: string;
      dataSourceId: string;
      partitionIndex: number;
    }) => runDeletedRecovery(caseId, dataSourceId, partitionIndex),
    onSuccess: async (result, request) => {
      if (
        request.caseId !== caseIdRef.current ||
        request.dataSourceId !== sourceIdRef.current ||
        result.dataSourceId !== request.dataSourceId
      ) {
        return;
      }
      setOffset(0n);
      setSelectedRecoveryId(undefined);
      setPreview(undefined);
      hashMutation.reset();
      await queryClient.invalidateQueries({
        queryKey: ['recovery', 'deleted', currentCase.data?.id ?? null, source?.id ?? null],
      });
    },
  });

  const readMutation = useMutation({
    mutationFn: async ({
      caseId,
      recovery,
      range,
    }: {
      caseId: string;
      recovery: DeletedFileRecovery;
      range: RecoveryProvenanceRange;
    }) => {
      const response = await readDeletedRecoveryRange(
        caseId,
        recovery.dataSourceId,
        recovery.id,
        range.logicalOffset,
        Number(range.length < BigInt(MAX_READ_LENGTH) ? range.length : BigInt(MAX_READ_LENGTH)),
      );
      return {
        caseId,
        dataSourceId: recovery.dataSourceId,
        recoveryId: response.recoveryId,
        offset: response.offset,
        bytes: response.data,
        declaredSize: response.declaredSize,
        eof: response.eof,
        verifiedRangeOrdinals: response.verifiedRangeOrdinals,
      };
    },
    onSuccess: ({ caseId, dataSourceId, ...result }, { recovery, range }) => {
      if (
        caseId === caseIdRef.current &&
        dataSourceId === sourceIdRef.current &&
        recovery.id === selectedRecoveryIdRef.current &&
        range.ordinal === selectedRangeOrdinalRef.current
      ) {
        setPreview(result satisfies DeletedRecoveryPreviewWindow);
      }
    },
  });

  const exportMutation = useMutation({
    mutationFn: async ({ caseId, recovery }: { caseId: string; recovery: DeletedFileRecovery }) => {
      const destinationPath = await saveDialog({ defaultPath: recoveredFileName(recovery) });
      if (!destinationPath) {
        return undefined;
      }
      const result = await exportDeletedRecovery(caseId, recovery.dataSourceId, recovery.id, destinationPath, false);
      return { caseId, dataSourceId: recovery.dataSourceId, result };
    },
    onSuccess: (outcome) => {
      if (outcome && outcome.caseId === caseIdRef.current && outcome.dataSourceId === sourceIdRef.current) {
        toast.success(i18n.t('recovery.exportSuccess', { bytes: outcome.result.bytesWritten }));
      }
    },
    onError: (error, request) => {
      if (request.caseId === caseIdRef.current) {
        toast.error(i18n.t('recovery.exportFailed', { message: errorMessage(error) }));
      }
    },
  });

  const resetScanMutation = scanMutation.reset;
  const resetReadMutation = readMutation.reset;
  const resetExportMutation = exportMutation.reset;
  const resetHashMutation = hashMutation.reset;
  useEffect(() => {
    resetScanMutation();
    resetReadMutation();
    resetExportMutation();
    resetHashMutation();
  }, [
    caseId,
    partitionIdentity,
    resetExportMutation,
    resetHashMutation,
    resetReadMutation,
    resetScanMutation,
    source?.id,
  ]);

  const hashSearch =
    hashMutation.variables?.caseId === caseId && hashMutation.variables?.dataSourceId === source?.id
      ? hashMutation.data
      : undefined;
  const recoveries = hashSearch?.matches ?? recoveryQuery.data?.recoveries ?? [];
  const selectedRecovery = recoveries.find((recovery) => recovery.id === selectedRecoveryId);
  const contentRanges = useMemo(() => verifiedContentRanges(selectedRecovery), [selectedRecovery]);

  useEffect(() => {
    if (selectedRecoveryId && !selectedRecovery) {
      setSelectedRecoveryId(undefined);
      setSelectedRangeOrdinal(undefined);
      setPreview(undefined);
    }
  }, [selectedRecovery, selectedRecoveryId]);

  useEffect(() => {
    if (!contentRanges.some((range) => range.ordinal === selectedRangeOrdinal)) {
      setSelectedRangeOrdinal(contentRanges[0]?.ordinal);
    }
  }, [contentRanges, selectedRangeOrdinal]);

  const missingScan = isMissingScan(recoveryQuery.error);
  let state: DeletedRecoveryViewState;
  if (partitions.length === 0) {
    state = 'unsupported';
  } else if (recoveryQuery.isLoading) {
    state = 'loading';
  } else if (hashSearch) {
    state = 'ready';
  } else if (missingScan) {
    state = 'unscanned';
  } else if (recoveryQuery.error) {
    state = 'error';
  } else if (recoveryQuery.data) {
    state = 'ready';
  } else {
    state = 'unscanned';
  }

  const scanError =
    scanMutation.variables?.caseId === caseId && scanMutation.variables?.dataSourceId === source?.id
      ? scanMutation.error
      : undefined;
  const readError =
    readMutation.variables?.caseId === caseId && readMutation.variables?.recovery.dataSourceId === source?.id
      ? readMutation.error
      : undefined;
  const exportError =
    exportMutation.variables?.caseId === caseId && exportMutation.variables?.recovery.dataSourceId === source?.id
      ? exportMutation.error
      : undefined;
  const hashError =
    hashMutation.variables?.caseId === caseId && hashMutation.variables?.dataSourceId === source?.id
      ? hashMutation.error
      : undefined;
  const operationError = scanError ?? readError ?? exportError;
  const error =
    recoveryQuery.error && !missingScan
      ? errorMessage(recoveryQuery.error)
      : operationError
        ? errorMessage(operationError)
        : undefined;
  const selectedRange = contentRanges.find((range) => range.ordinal === selectedRangeOrdinal);
  const scanResult = scanMutation.data;
  const exportResult = exportMutation.data;

  function selectPartition(partitionIndex: number) {
    setSelectedPartitionIndex(partitionIndex);
    setOffset(0n);
    setSelectedRecoveryId(undefined);
    setSelectedRangeOrdinal(undefined);
    setPreview(undefined);
    scanMutation.reset();
    readMutation.reset();
    exportMutation.reset();
    hashMutation.reset();
  }

  function selectRecovery(recoveryId: string) {
    setSelectedRecoveryId(recoveryId);
    setSelectedRangeOrdinal(undefined);
    setPreview(undefined);
    readMutation.reset();
    exportMutation.reset();
  }

  function changePage(nextOffset: bigint) {
    setOffset(nextOffset);
    setSelectedRecoveryId(undefined);
    setSelectedRangeOrdinal(undefined);
    setPreview(undefined);
  }

  return {
    partitions,
    pngCarving,
    zipCarving,
    selectedPartitionIndex,
    selectPartition,
    state,
    error,
    page: recoveryQuery.data,
    recoveries,
    total: hashSearch ? BigInt(hashSearch.matches.length) : (recoveryQuery.data?.total ?? 0n),
    failures:
      scanResult && scanMutation.variables?.caseId === caseId && scanResult.dataSourceId === source?.id
        ? scanResult.failures
        : [],
    selectedRecovery,
    selectedRecoveryId,
    selectRecovery,
    contentRanges,
    selectedRangeOrdinal,
    selectRange: (ordinal) => {
      setSelectedRangeOrdinal(ordinal);
      setPreview(undefined);
    },
    preview,
    lastExport:
      exportResult && exportResult.caseId === caseId && exportResult.dataSourceId === source?.id
        ? exportResult.result
        : undefined,
    hashQuery,
    hashQueryValid: isValidRecoveryHash(hashQuery),
    hashSearch,
    hashSearchError: hashError ? errorMessage(hashError) : undefined,
    setHashQuery: (value) => {
      const normalized = value.trim().toLowerCase();
      setHashQueryState(normalized);
      if (hashSearch && normalized !== hashSearch.normalizedHash) {
        hashMutation.reset();
      }
    },
    runHashSearch: () => {
      if (caseId && source?.id && isValidRecoveryHash(hashQuery)) {
        hashMutation.mutate({ caseId, dataSourceId: source.id, hash: hashQuery });
      }
    },
    clearHashSearch: () => {
      setHashQueryState('');
      hashMutation.reset();
      setSelectedRecoveryId(undefined);
      setSelectedRangeOrdinal(undefined);
      setPreview(undefined);
    },
    scanning: scanMutation.isPending,
    hashSearching: hashMutation.isPending,
    reading: readMutation.isPending,
    exporting: exportMutation.isPending,
    runScan: () => {
      if (caseId && source?.id && selectedPartitionIndex !== undefined) {
        scanMutation.mutate({ caseId, dataSourceId: source.id, partitionIndex: selectedPartitionIndex });
      }
    },
    readSelectedRange: () => {
      if (caseId && selectedRecovery && selectedRange) {
        readMutation.mutate({ caseId, recovery: selectedRecovery, range: selectedRange });
      }
    },
    exportSelected: () => {
      if (caseId && selectedRecovery?.completeness === 'complete') {
        exportMutation.mutate({ caseId, recovery: selectedRecovery });
      }
    },
    hasPreviousPage: !hashSearch && offset > 0n,
    hasNextPage: !hashSearch && offset + BigInt(recoveries.length) < (recoveryQuery.data?.total ?? 0n),
    previousPage: () => changePage(offset > BigInt(PAGE_SIZE) ? offset - BigInt(PAGE_SIZE) : 0n),
    nextPage: () => changePage(offset + BigInt(PAGE_SIZE)),
  };
}
