import { useEffect, useMemo, useState } from 'react';
import { useInfiniteQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { useStructureRunStatus } from '@/features/structure-runs';
import { discoverStorage, listStorageObjects, type StorageSubmission } from '@/lib/api/infrastructure';
import { authorizedRanges, type RangeDraft } from '../logic/storage-selection';
import { dataSourceQualifiedName, sourceKindLabel } from '@/lib/data-source-utils';
import { errorMessage } from '@/lib/errors';
import type { DataSourceSummary } from '@/types/models';

const discoverable = new Set(['raw', 'e01', 'md_raid', 'lvm_logical_volume', 'ceph_rbd', 'nested_range']);

export function useStorageWorkspace(caseId: string | undefined, sources: DataSourceSummary[], open: boolean) {
  const [history, setHistory] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [selection, setSelection] = useState(new Map<string, RangeDraft[]>());
  const [selectedVersion, setSelectedVersion] = useState('');
  const [versionFilter, setVersionFilter] = useState<string>();
  const cache = useQueryClient();
  const rows = useMemo(
    () =>
      sources.flatMap((source) => {
        const capture = source.capture;
        if (!capture?.source || capture.source.caseId !== caseId || !discoverable.has(source.kind)) return [];
        if ((source.kind === 'ceph_rbd' || source.kind === 'nested_range') && source.importState !== 'ready') return [];
        const key = JSON.stringify([caseId, source.id, capture.source.revision.toString(), capture.acquisitionId]);
        return [
          {
            key,
            capture,
            name: dataSourceQualifiedName(source),
            kind: sourceKindLabel(source.kind),
            partitions: source.partitions.filter((partition) => partition.length > 0n),
          },
        ];
      }),
    [caseId, sources],
  );
  const selected = rows.filter((row) => selection.has(row.key));
  const inputs = selected.flatMap(({ key, capture }) => {
    const ranges = authorizedRanges(selection.get(key)!);
    return ranges ? [{ capture, ranges }] : [];
  });
  const submission = useMutation({
    mutationFn: (request: StorageSubmission) => discoverStorage(caseId!, request),
    retry: false,
  });
  const reference = submission.data?.caseId === caseId ? submission.data : undefined;
  const run = useStructureRunStatus(reference?.runId, expanded);
  const state = run.summary?.state;
  const running = submission.isPending || (!!reference && (!state || state === 'queued' || state === 'running'));
  const page = useInfiniteQuery({
    queryKey: ['infrastructure', 'storage-objects', caseId, history, versionFilter],
    queryFn: ({ pageParam }) => listStorageObjects(caseId!, history, pageParam, versionFilter),
    initialPageParam: undefined as bigint | undefined,
    getNextPageParam: (value) => value.nextSequence,
    enabled: !!caseId && open,
  });
  useEffect(() => {
    if (!reference || !state || running) return;
    void cache.invalidateQueries({ queryKey: ['infrastructure'] });
    void cache.invalidateQueries({ queryKey: ['case', 'data-sources', caseId] });
  }, [cache, caseId, reference, state, running, run.summary?.attemptId]);
  const objects = page.data?.pages.flatMap((value) => value.objects) ?? [];
  const current = objects.find((item) => item.versionId === selectedVersion);
  const error = submission.error ?? page.error;
  return {
    rows,
    selection,
    setRanges: (key: string, ranges?: RangeDraft[]) =>
      setSelection((current) => {
        const next = new Map(current);
        if (ranges) next.set(key, ranges);
        else next.delete(key);
        return next;
      }),
    selectedCount: selected.length,
    invalid: inputs.length !== selected.length,
    canDiscover: !running && inputs.length > 0 && inputs.length === selected.length,
    running,
    discover: (mode: 'automatic' | 'inspect') => submission.mutate({ mode, inputs }),
    publish:
      current?.current && current.state === 'planned'
        ? () => submission.mutate({ mode: 'selected', planId: current.versionId })
        : undefined,
    run: reference && run,
    expanded,
    setExpanded,
    history,
    setHistory,
    objects,
    current,
    versionFilter,
    openVersion: (id: string) => {
      setSelectedVersion(id);
      setVersionFilter(id);
      setHistory(true);
    },
    clearFilter: () => setVersionFilter(undefined),
    select: setSelectedVersion,
    loading: page.isLoading,
    error: error && errorMessage(error),
    hasMore: page.hasNextPage,
    fetchingMore: page.isFetchingNextPage,
    loadMore: () => void page.fetchNextPage(),
    refresh: page.refetch,
  };
}
