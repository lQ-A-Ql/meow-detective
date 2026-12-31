import { useMemo, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { getStorageRangePlan } from '@/lib/api/infrastructure';
import { errorMessage } from '@/lib/errors';
import type { DataSourceSummary } from '@/types/models';
import { dependencies, storageOperations, storageRange } from '../logic/storage-range';

const blockKinds = new Set(['raw', 'e01', 'md_raid', 'lvm_logical_volume', 'ceph_rbd']);

type Selection = { id: string; revision: bigint };

export function useStorageDependencies(
  caseId: string | undefined,
  sources: DataSourceSummary[],
  names: ReadonlyMap<string, string>,
  open: boolean,
) {
  const [selection, setSelection] = useState<Selection>();
  const [start, setStart] = useState('');
  const [length, setLength] = useState('');
  const [request, setRequest] = useState<{ start: bigint; length: bigint }>();
  const [limit, setLimit] = useState(64);
  const rows = useMemo(
    () =>
      sources.flatMap((source) => {
        const ref = source.capture?.source;
        if (!ref || ref.caseId !== caseId) return [];
        return [{ id: source.id, name: source.name, revision: ref.revision, source }];
      }),
    [caseId, sources],
  );
  const byId = useMemo(() => new Map(rows.map((row) => [row.id, row])), [rows]);
  const resolve = (id: string, revision: bigint | undefined) => {
    const row = byId.get(id);
    return row?.revision === revision ? row : undefined;
  };
  const current = selection && resolve(selection.id, selection.revision);
  const links = useMemo(() => current && dependencies(sources, current.source), [current, sources]);
  const canMap =
    !!current &&
    blockKinds.has(current.source.kind) &&
    ['ready', 'ready_metadata'].includes(current.source.importState ?? '');
  const range = storageRange(start, length);
  const query = useQuery({
    queryKey: [
      'infrastructure',
      'range',
      caseId,
      current?.id,
      current?.revision.toString(),
      request?.start.toString(),
      request?.length.toString(),
    ],
    queryFn: () => getStorageRangePlan(caseId!, current!.id, current!.revision, request!.start, request!.length),
    enabled: open && canMap && !!request,
    retry: false,
    gcTime: 0,
  });
  const plan = canMap && request && !query.isError ? query.data?.plan : undefined;
  const domains = plan && query.data?.domains;
  const labels = (ids: string[]) => ids.map((id) => names.get(id) ?? id).join(', ');
  const operations = useMemo(() => (plan ? storageOperations(plan, names) : []), [plan, names]);
  const select = (id: string, revision: bigint) => {
    setSelection({ id, revision });
    setStart('');
    setLength('');
    setRequest(undefined);
  };
  return {
    rows,
    current,
    links,
    select,
    available: (id: string, revision: bigint | undefined) => !!resolve(id, revision),
    canMap,
    start,
    length,
    change: (startText: string, lengthText: string) => {
      setStart(startText);
      setLength(lengthText);
      setRequest(undefined);
    },
    invalid: Boolean(start && length && !range),
    canSubmit: !!range && !query.isFetching,
    submit: () => {
      setLimit(64);
      if (request) void query.refetch();
      else setRequest(range);
    },
    loading: query.isFetching,
    error: query.error && errorMessage(query.error),
    domains: domains && {
      roots: labels(domains.roots),
      shared: labels(domains.sharedRoots),
      lost: labels(domains.lostOnFailure),
    },
    operations: operations.slice(0, limit),
    more: operations.length > limit,
    loadMore: () => setLimit((current) => current + 64),
    refresh: () => {
      if (canMap && request) void query.refetch();
    },
  };
}

export type StorageDependencyModel = ReturnType<typeof useStorageDependencies>;
