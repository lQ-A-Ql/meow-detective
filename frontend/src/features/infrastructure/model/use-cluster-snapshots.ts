import { useMemo, useState } from 'react';
import { useInfiniteQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { listClusterScopes, recordTopologyJudgment } from '@/lib/api/infrastructure';
import { errorMessage } from '@/lib/errors';
import { judgmentPeriod, periodInput, sameRelation, type Relation } from '../logic/judgments';

const reviewStates = new Set(['REVIEW_REQUIRED', 'JUDGMENT_CONFLICT', 'UNMATCHED_ENDPOINT', 'OUTSIDE_PERIOD']);

export function useClusterSnapshots(caseId: string | undefined, open: boolean) {
  const [history, setHistory] = useState(false);
  const [snapshotId, setSnapshotId] = useState('');
  const [selection, setSelection] = useState<Relation & { expectedEvent?: bigint }>();
  const [limit, setLimit] = useState(64);
  const [from, setFrom] = useState('');
  const [until, setUntil] = useState('');
  const period = judgmentPeriod(from, until);
  const [actor, setActor] = useState('');
  const [reason, setReason] = useState('');
  const cache = useQueryClient();
  const query = useInfiniteQuery({
    queryKey: ['infrastructure', 'cluster-snapshots', caseId, history],
    queryFn: ({ pageParam }) => listClusterScopes(caseId!, history, pageParam),
    initialPageParam: undefined as bigint | undefined,
    getNextPageParam: (page) => page.nextSequence,
    enabled: !!caseId && open,
  });
  const rows = useMemo(
    () =>
      query.data?.pages.flatMap((page) =>
        page.snapshots.map((snapshot) => ({
          ...snapshot,
          reviewCount: snapshot.judgments.filter((event) => reviewStates.has(event.reviewState)).length,
        })),
      ) ?? [],
    [query.data],
  );
  const current = rows.find((snapshot) => snapshot.id === snapshotId);
  const member = current?.relations.find((entry) => sameRelation(entry, selection));
  const prior = current?.judgments.find((event) => sameRelation(event.judgment, selection));
  const canDismiss = !!prior?.judgment && prior.judgment.snapshotId !== current?.id;
  const stale = selection?.expectedEvent !== prior?.sequence;
  const mutation = useMutation({
    mutationFn: (decision: 'confirm' | 'reject' | 'revoke' | 'dismiss') =>
      recordTopologyJudgment(caseId!, {
        snapshotId,
        sourceId: selection!.sourceId,
        targetId: selection!.targetId,
        ...period,
        role: selection!.role,
        actor,
        reason,
        decision,
        previousEvent: selection!.expectedEvent,
      }),
    onSuccess: () => {
      setReason('');
      setSelection(undefined);
    },
    onSettled: () => cache.invalidateQueries({ queryKey: ['infrastructure', 'cluster-snapshots', caseId] }),
    retry: false,
  });
  const selectMember = (entry?: Relation) => {
    const previous = current?.judgments.find((event) => sameRelation(event.judgment, entry));
    setSelection(entry && { ...entry, expectedEvent: previous?.sequence });
    setFrom(periodInput(previous?.judgment?.validFrom));
    setUntil(periodInput(previous?.judgment?.validUntil));
    setReason('');
    mutation.reset();
  };
  const error = query.error ?? mutation.error;
  return {
    history,
    setHistory,
    rows,
    current,
    relations: current?.relations.slice(0, limit) ?? [],
    moreRelations: (current?.relations.length ?? 0) > limit,
    showMore: () => setLimit((value) => value + 64),
    member,
    selection,
    selectSnapshot: (id: string) => {
      setSnapshotId(id);
      setLimit(64);
      selectMember();
    },
    selectMember,
    from,
    setFrom,
    until,
    setUntil,
    invalidPeriod: !period,
    stale,
    actor,
    setActor,
    reason,
    setReason,
    canSubmit: Boolean(
      current?.current &&
      (member || canDismiss) &&
      !stale &&
      period &&
      actor.trim() &&
      reason.trim() &&
      !mutation.isPending,
    ),
    canDismiss,
    canRevoke:
      prior?.judgment?.snapshotId === current?.id && ['confirm', 'reject'].includes(prior?.judgment?.decision ?? ''),
    submit: mutation.mutate,
    loading: query.isLoading,
    error: error && errorMessage(error),
    refresh: query.refetch,
    hasMore: query.hasNextPage,
    fetchingMore: query.isFetchingNextPage,
    loadMore: () => void query.fetchNextPage({ cancelRefetch: false }),
  };
}
