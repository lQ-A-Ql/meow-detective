import { useEffect, useMemo, useState } from 'react';
import { useInfiniteQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { useStructureRunStatus } from '@/features/structure-runs';
import { discoverStorage, listStorageObjects } from '@/lib/api/infrastructure';
import { dataSourceQualifiedName, sourceKindLabel } from '@/lib/data-source-utils';
import { errorMessage } from '@/lib/errors';
import type { DataSourceSummary } from '@/types/models';

const discoverable = new Set(['raw', 'e01', 'md_raid', 'lvm_logical_volume']);

export function useStorageWorkspace(caseId: string | undefined, sources: DataSourceSummary[]) {
  const [open, setOpen] = useState(false);
  const [history, setHistory] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [selection, setSelection] = useState(new Set<string>());
  const [selectedVersion, setSelectedVersion] = useState('');
  const cache = useQueryClient();
  const rows = useMemo(
    () =>
      sources.flatMap((source) => {
        const capture = source.capture;
        if (!capture?.source || capture.source.caseId !== caseId || !discoverable.has(source.kind)) return [];
        const key = JSON.stringify([caseId, source.id, capture.source.revision.toString(), capture.acquisitionId]);
        return [{ key, capture, name: dataSourceQualifiedName(source), kind: sourceKindLabel(source.kind) }];
      }),
    [caseId, sources],
  );
  const selected = rows.filter((row) => selection.has(row.key));
  const submission = useMutation({
    mutationFn: () =>
      discoverStorage(
        caseId!,
        selected.map((row) => row.capture),
      ),
    retry: false,
  });
  const reference = submission.data?.caseId === caseId ? submission.data : undefined;
  const run = useStructureRunStatus(reference?.runId, expanded);
  const state = run.summary?.state;
  const running = submission.isPending || (!!reference && (!state || state === 'queued' || state === 'running'));
  const page = useInfiniteQuery({
    queryKey: ['storage-objects', caseId, history],
    queryFn: ({ pageParam }) => listStorageObjects(caseId!, history, pageParam),
    initialPageParam: undefined as bigint | undefined,
    getNextPageParam: (value) => value.nextSequence,
    enabled: !!caseId && open,
  });
  useEffect(() => {
    if (!reference || !state || running) return;
    void cache.invalidateQueries({ queryKey: ['storage-objects', caseId] });
    void cache.invalidateQueries({ queryKey: ['case', 'data-sources', caseId] });
    void cache.invalidateQueries({ queryKey: ['infrastructure', 'graph', caseId] });
  }, [cache, caseId, reference, state, running, run.summary?.attemptId]);
  const objects = page.data?.pages.flatMap((value) => value.objects) ?? [];
  const error = submission.error ?? page.error;
  return {
    open,
    toggle: () => setOpen((value) => !value),
    rows,
    names: new Map(sources.map((source) => [source.id, dataSourceQualifiedName(source)])),
    selection,
    setChecked: (key: string, checked: boolean) =>
      setSelection((current) => {
        const next = new Set(current);
        if (checked) next.add(key);
        else next.delete(key);
        return next;
      }),
    selectedCount: selected.length,
    running,
    discover: () => submission.mutate(),
    run: reference && run,
    expanded,
    setExpanded,
    history,
    setHistory,
    objects,
    current: objects.find((item) => item.versionId === selectedVersion),
    select: setSelectedVersion,
    loading: page.isLoading,
    error: error && errorMessage(error),
    hasMore: page.hasNextPage,
    fetchingMore: page.isFetchingNextPage,
    loadMore: () => void page.fetchNextPage(),
    refresh: page.refetch,
  };
}

export type StorageWorkspaceModel = ReturnType<typeof useStorageWorkspace>;
