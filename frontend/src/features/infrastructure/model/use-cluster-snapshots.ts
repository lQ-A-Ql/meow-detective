import { useState } from 'react';
import { useInfiniteQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { listClusterScopes, recordTopologyJudgment } from '@/lib/api/infrastructure';
import { dataSourceQualifiedName } from '@/lib/data-source-utils';
import { errorMessage } from '@/lib/errors';
import type { DataSourceSummary } from '@/types/models';
import type { ClusterMember } from '@/gen/proto/meow/infrastructure/v1/graph_pb';

export function useClusterSnapshots(caseId: string | undefined, sources: DataSourceSummary[]) {
  const [open, setOpen] = useState(false);
  const [history, setHistory] = useState(false);
  const [snapshotId, setSnapshotId] = useState('');
  const [selection, setSelection] = useState<ClusterMember>();
  const [actor, setActor] = useState('');
  const [reason, setReason] = useState('');
  const cache = useQueryClient();
  const query = useInfiniteQuery({
    queryKey: ['cluster-snapshots', caseId, history],
    queryFn: ({ pageParam }) => listClusterScopes(caseId!, history, pageParam),
    initialPageParam: undefined as bigint | undefined,
    getNextPageParam: (page) => page.nextSequence,
    enabled: !!caseId && open,
  });
  const rows = query.data?.pages.flatMap((page) => page.snapshots) ?? [];
  const current = rows.find((snapshot) => snapshot.id === snapshotId);
  const member = current?.members.find(
    (entry) => entry.sourceId === selection?.sourceId && entry.role === selection.role,
  );
  const prior = current?.judgments.find(
    (event) => event.judgment?.sourceId === member?.sourceId && event.judgment?.role === member?.role,
  );
  const mutation = useMutation({
    mutationFn: (decision: 'confirm' | 'reject' | 'revoke') =>
      recordTopologyJudgment(caseId!, {
        snapshotId,
        sourceId: member!.sourceId,
        role: member!.role,
        actor,
        reason,
        decision,
        previousEvent: prior?.sequence,
      }),
    onSuccess: () => setReason(''),
    onSettled: () => cache.invalidateQueries({ queryKey: ['cluster-snapshots', caseId] }),
    retry: false,
  });
  const error = query.error ?? mutation.error;
  return {
    open,
    toggle: () => setOpen((value) => !value),
    history,
    setHistory,
    rows,
    current,
    member,
    prior,
    names: new Map(sources.map((source) => [source.id, dataSourceQualifiedName(source)])),
    selectSnapshot: (id: string) => {
      setSnapshotId(id);
      setSelection(undefined);
      setReason('');
      mutation.reset();
    },
    selectMember: (entry: ClusterMember) => {
      setSelection(entry);
      setReason('');
      mutation.reset();
    },
    actor,
    setActor,
    reason,
    setReason,
    canSubmit: Boolean(current?.current && member && actor.trim() && reason.trim() && !mutation.isPending),
    canRevoke: prior?.judgment?.snapshotId === current?.id && prior?.judgment?.decision !== 'revoke',
    submit: mutation.mutate,
    loading: query.isLoading,
    error: error && errorMessage(error),
    refresh: query.refetch,
    hasMore: query.hasNextPage,
    loadMore: () => void query.fetchNextPage(),
  };
}

export type ClusterSnapshotModel = ReturnType<typeof useClusterSnapshots>;
