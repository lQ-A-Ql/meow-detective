import { useCallback, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router';
import { selectedResultPublication } from '@/lib/result-publication';
import { sameEvidenceReference } from '@/lib/evidence-reference';
import {
  useInfiniteTimelineEvents,
  useRebuildTimelineProjection,
  useTimelineEventById,
  useTimelineFacets,
  useTimelineProjectionStatus,
} from '@/features/timeline/hooks';
import { useTimelineSelectionModel } from '@/features/timeline/use-timeline-page-model';
import { useCapabilityMatrix } from '@/features/capability';
import { selectCapabilityProgressRows } from '@/features/capability';
import { CapabilityKind } from '@/types/models';
import { useDataSources } from '@/lib/query/case-session';
import type { TimelineEvent } from '@/types/models';

const MIN_BUCKET_COUNT = 20;
const MAX_BUCKET_COUNT = 180;
const BUCKET_STEP = 20;
const DEFAULT_BUCKET_COUNT = 60;

function buildTimelineBars(
  histogram: Array<{ count: number; startTs: string; endTs: string }>,
  bucketCount: number,
): Array<{ height: number; count: number; startTs?: string; endTs?: string }> {
  if (histogram.length === 0) {
    return Array.from({ length: bucketCount }, () => ({ height: 0, count: 0 }));
  }
  const counts = histogram.map((bucket) => bucket.count);
  const maxCount = Math.max(...counts, 1);
  return histogram.map((bucket) => ({
    height: (bucket.count / maxCount) * 100,
    count: bucket.count,
    startTs: bucket.startTs,
    endTs: bucket.endTs,
  }));
}

function formatTimestamp(timestamp: string): string {
  const date = new Date(timestamp);
  if (!Number.isFinite(date.getTime())) {
    return timestamp.slice(0, 16);
  }
  return date.toLocaleString('zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });
}

function isValidDateInput(value: string): boolean {
  return value === '' || Number.isFinite(Date.parse(value));
}

function toIsoOrUndefined(value: string): string | undefined {
  return value && isValidDateInput(value) ? new Date(value).toISOString() : undefined;
}

function toDateTimeLocal(timestamp: string): string | undefined {
  const date = new Date(timestamp);
  if (!Number.isFinite(date.getTime())) return undefined;
  const local = new Date(date.getTime() - date.getTimezoneOffset() * 60_000);
  return local.toISOString().slice(0, 19);
}

/** Owns timeline query, selection, filter state, and navigation orchestration. */
export function useTimelineWorkspaceModel() {
  const [params, setParams] = useSearchParams();
  const batchId = params.get('batchId') ?? undefined;
  const batchScoped = batchId !== undefined;
  const [draftTimeStart, setDraftTimeStart] = useState('');
  const [draftTimeEnd, setDraftTimeEnd] = useState('');
  const [timeStart, setTimeStart] = useState('');
  const [timeEnd, setTimeEnd] = useState('');
  const [eventType, setEventType] = useState('');
  const [bucketCount, setBucketCount] = useState(DEFAULT_BUCKET_COUNT);
  const draftDatesValid = isValidDateInput(draftTimeStart) && isValidDateInput(draftTimeEnd);
  const normalizedTimeStart = useMemo(() => toIsoOrUndefined(timeStart), [timeStart]);
  const normalizedTimeEnd = useMemo(() => toIsoOrUndefined(timeEnd), [timeEnd]);
  const filters = {
    batchId,
    timeStart: normalizedTimeStart,
    timeEnd: normalizedTimeEnd,
    eventType: eventType || undefined,
  };
  const timelineQuery = useInfiniteTimelineEvents(filters);
  const facetsQuery = useTimelineFacets({ ...filters, bucketCount });
  const projectionStatusQuery = useTimelineProjectionStatus();
  const { data: capabilityMatrix } = useCapabilityMatrix();
  const { data: dataSources } = useDataSources();
  const timelineCapabilities = useMemo(
    () => selectCapabilityProgressRows(capabilityMatrix, CapabilityKind.TIMELINE),
    [capabilityMatrix],
  );
  const rebuildProjectionMutation = useRebuildTimelineProjection();
  const rebuildProjection = useCallback(
    (dataSourceId?: string) => rebuildProjectionMutation.mutate(dataSourceId),
    [rebuildProjectionMutation],
  );
  const { fetchNextPage, refetch: refetchTimeline } = timelineQuery;
  const { refetch: refetchFacets } = facetsQuery;
  const loadContextKey = JSON.stringify(filters);
  const events = useMemo(
    () => (timelineQuery.data?.pages ?? []).flatMap((page) => page?.items ?? []),
    [timelineQuery.data],
  );
  const totalEvents = facetsQuery.data?.totalEvents ?? 0;
  const { eventLookupReference, jumpToSource, selectedTimelineReference, selectTimeline } = useTimelineSelectionModel();
  const selectedTimelineEvent = useTimelineEventById(batchScoped ? undefined : eventLookupReference);
  const showAllSources = useCallback(() => {
    selectTimeline(undefined);
    const next = new URLSearchParams(params);
    next.delete('batchId');
    setParams(next);
  }, [params, selectTimeline, setParams]);

  const selectedFromPage = selectedTimelineReference
    ? selectedTimelineReference.target.case === 'timeline'
      ? events.find((event) => sameEvidenceReference(event.evidenceRef, selectedTimelineReference))
      : events.find((event) => event.sourceRef && sameEvidenceReference(event.sourceRef, selectedTimelineReference))
    : events[0];
  const selectedEvent = batchScoped
    ? (selectedFromPage ?? events[0])
    : (selectedTimelineEvent.data ?? selectedFromPage);
  const tableEvents = useMemo(() => {
    if (
      batchScoped ||
      !selectedTimelineEvent.data ||
      events.some((event) => sameEvidenceReference(event.evidenceRef, selectedTimelineEvent.data!.evidenceRef))
    ) {
      return events;
    }
    return [selectedTimelineEvent.data, ...events];
  }, [batchScoped, events, selectedTimelineEvent.data]);
  const eventTypes = useMemo(
    () => (facetsQuery.data?.eventTypes ?? []).map((entry) => entry.value),
    [facetsQuery.data?.eventTypes],
  );
  const sourceCount = facetsQuery.data?.dataSources?.length ?? 0;
  const bars = useMemo(
    () => buildTimelineBars(facetsQuery.data?.histogram ?? [], bucketCount),
    [bucketCount, facetsQuery.data?.histogram],
  );
  const timeRange = useMemo(() => {
    if (!facetsQuery.data?.startTs || !facetsQuery.data.endTs) {
      return { start: '-', end: '-' };
    }
    return {
      start: formatTimestamp(facetsQuery.data.startTs),
      end: formatTimestamp(facetsQuery.data.endTs),
    };
  }, [facetsQuery.data?.endTs, facetsQuery.data?.startTs]);

  const applyDateRange = useCallback(() => {
    if (!draftDatesValid) {
      return;
    }
    selectTimeline(undefined);
    setTimeStart(draftTimeStart);
    setTimeEnd(draftTimeEnd);
  }, [draftDatesValid, draftTimeEnd, draftTimeStart, selectTimeline]);
  const clearFilters = useCallback(() => {
    selectTimeline(undefined);
    setDraftTimeStart('');
    setDraftTimeEnd('');
    setTimeStart('');
    setTimeEnd('');
    setEventType('');
  }, [selectTimeline]);
  const zoomIn = useCallback(() => {
    setBucketCount((current) => Math.min(MAX_BUCKET_COUNT, current + BUCKET_STEP));
  }, []);
  const zoomOut = useCallback(() => {
    setBucketCount((current) => Math.max(MIN_BUCKET_COUNT, current - BUCKET_STEP));
  }, []);
  const onEventRowClick = useCallback((event: TimelineEvent) => selectTimeline(event.evidenceRef), [selectTimeline]);
  const selectEventType = useCallback(
    (value: string) => {
      selectTimeline(undefined);
      setEventType(value === '__all__' ? '' : value);
    },
    [selectTimeline],
  );
  const selectTimeBucket = useCallback(
    (bar: { startTs?: string; endTs?: string }) => {
      if (!bar.startTs || !bar.endTs) return;
      const start = toDateTimeLocal(bar.startTs);
      const end = toDateTimeLocal(bar.endTs);
      if (!start || !end) return;
      selectTimeline(undefined);
      setDraftTimeStart(start);
      setDraftTimeEnd(end);
      setTimeStart(start);
      setTimeEnd(end);
    },
    [selectTimeline],
  );
  const selectTimeRange = useCallback(
    (start: string, end: string) => {
      const nextStart = toDateTimeLocal(start);
      const nextEnd = toDateTimeLocal(end);
      if (!nextStart || !nextEnd) return;
      selectTimeline(undefined);
      setDraftTimeStart(nextStart);
      setDraftTimeEnd(nextEnd);
      setTimeStart(nextStart);
      setTimeEnd(nextEnd);
    },
    [selectTimeline],
  );
  const loadNextPage = useCallback(() => {
    void fetchNextPage();
  }, [fetchNextPage]);
  const retry = useCallback(() => {
    void refetchTimeline();
    void refetchFacets();
  }, [refetchFacets, refetchTimeline]);

  return {
    bars,
    batchScoped,
    showAllSources,
    bucketCount,
    clearFilters,
    draftDatesValid,
    draftTimeEnd,
    draftTimeStart,
    eventType,
    eventTypes,
    events,
    loadContextKey,
    loadNextPage,
    loadStateKey: timelineQuery.dataUpdatedAt,
    loadingMore: timelineQuery.isFetchingNextPage,
    loadMoreFailed: timelineQuery.isFetchNextPageError,
    hasMore: timelineQuery.hasNextPage,
    initialLoadFailed: (timelineQuery.isError || facetsQuery.isError) && events.length === 0,
    onEventRowClick,
    applyDateRange,
    retry,
    projectionState: projectionStatusQuery.data?.state,
    projectionSources: projectionStatusQuery.data?.sources ?? [],
    projectionRebuilding: rebuildProjectionMutation.isPending,
    projectionRebuildingSourceId: rebuildProjectionMutation.isPending
      ? rebuildProjectionMutation.variables?.dataSourceId
      : undefined,
    projectionRebuildError: rebuildProjectionMutation.error,
    timelineCapabilities,
    dataSources: dataSources ?? [],
    rebuildProjection,
    selectedEvent,
    setDraftTimeEnd,
    setDraftTimeStart,
    selectEventType,
    selectTimeBucket,
    selectTimeRange,
    timelineStartTs: facetsQuery.data?.startTs,
    timelineEndTs: facetsQuery.data?.endTs,
    selectedTimeStart: normalizedTimeStart,
    selectedTimeEnd: normalizedTimeEnd,
    sourceCount,
    middleTimestamp: facetsQuery.data?.histogram?.length
      ? formatTimestamp(facetsQuery.data.histogram[Math.floor(facetsQuery.data.histogram.length / 2)].startTs)
      : '',
    tableEvents,
    selectedResultPublication: selectedResultPublication(selectedEvent?.origin),
    timeRange,
    totalEvents,
    canZoomIn: bucketCount < MAX_BUCKET_COUNT,
    canZoomOut: bucketCount > MIN_BUCKET_COUNT,
    zoomIn,
    zoomOut,
    jumpToSource,
  };
}

export type TimelineWorkspaceModel = ReturnType<typeof useTimelineWorkspaceModel>;
