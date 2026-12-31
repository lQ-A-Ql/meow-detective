import { COMMANDS } from './commands';
import { apiClient } from './client';
import type { TimelineEvent, TimelineFacets, TimelineFacetsRequest, TimelineProjectionStatus } from '@/types/models';
import {
  GetTimelineEventsRequestSchema,
  GetTimelineEventsResponseSchema,
  GetTimelineEventByIdRequestSchema,
  GetTimelineEventByIdResponseSchema,
} from '@/gen/proto/meow/timeline/v1/timeline_pb';
import {
  GetTimelineFacetsRequestSchema,
  GetTimelineFacetsResponseSchema,
} from '@/gen/proto/meow/timeline/facets/v1/facets_pb';
import {
  GetTimelineProjectionStatusRequestSchema,
  GetTimelineProjectionStatusResponseSchema,
  RebuildTimelineProjectionRequestSchema,
  RebuildTimelineProjectionResponseSchema,
  ProjectionState,
  type TimelineProjectionStatus as ProjectionMessage,
} from '@/gen/proto/meow/timeline/projection/v1/projection_pb';
import { protobufValue } from './protobuf';
import { attributeFields, displayCount } from './attributes-codec';
import { requireResultOrigin, requireResultReference, requireSourceReference } from './result-reference';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

export interface PagedResponse<T> {
  total: number;
  items: T[];
  nextCursor?: string;
}

export interface TimelineRequest {
  batchId?: string;
  offset?: number;
  limit?: number;
  timeStart?: string;
  timeEnd?: string;
  eventType?: string;
  cursor?: string;
}

export async function getTimelineEvents(
  caseId: string,
  request?: TimelineRequest,
): Promise<PagedResponse<TimelineEvent>> {
  const response = await apiClient.requestProto(
    COMMANDS.timeline.GET_TIMELINE_EVENTS,
    GetTimelineEventsRequestSchema,
    { ...request, caseId, offset: BigInt(request?.offset ?? 0) },
    GetTimelineEventsResponseSchema,
  );
  const page = protobufValue(response.result);
  return {
    total: displayCount(page.total),
    nextCursor: page.nextCursor,
    items: page.items.map((value) => ({
      ...value,
      attrs: attributeFields(value.attrs),
      evidenceRef: requireResultReference(value.evidenceRef, 'timeline'),
      origin: requireResultOrigin(value.origin),
      sourceRef: value.sourceRef ? requireSourceReference(value.sourceRef) : undefined,
    })),
  };
}

export async function getTimelineEventById(reference: EvidenceRef): Promise<TimelineEvent | null> {
  const response = await apiClient.requestProto(
    COMMANDS.timeline.GET_TIMELINE_EVENT_BY_ID,
    GetTimelineEventByIdRequestSchema,
    { eventRef: requireResultReference(reference, 'timeline') },
    GetTimelineEventByIdResponseSchema,
  );
  const value = protobufValue(response.result);
  return {
    ...value,
    attrs: attributeFields(value.attrs),
    evidenceRef: requireResultReference(value.evidenceRef, 'timeline'),
    origin: requireResultOrigin(value.origin),
    sourceRef: value.sourceRef ? requireSourceReference(value.sourceRef) : undefined,
  };
}

export async function getTimelineFacets(caseId: string, request?: TimelineFacetsRequest): Promise<TimelineFacets> {
  const response = await apiClient.requestProto(
    COMMANDS.timeline.GET_TIMELINE_FACETS,
    GetTimelineFacetsRequestSchema,
    { ...request, caseId },
    GetTimelineFacetsResponseSchema,
  );
  const value = protobufValue(response.result);
  return {
    ...value,
    totalEvents: displayCount(value.totalEvents),
    eventTypes: value.eventTypes.map((entry) => ({ ...entry, count: displayCount(entry.count) })),
    dataSources: value.dataSources.map((entry) => ({ ...entry, count: displayCount(entry.count) })),
    histogram: value.histogram.map((entry) => ({ ...entry, count: displayCount(entry.count) })),
  };
}

export async function getTimelineProjectionStatus(caseId: string): Promise<TimelineProjectionStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.timeline.GET_TIMELINE_PROJECTION_STATUS,
    GetTimelineProjectionStatusRequestSchema,
    { caseId },
    GetTimelineProjectionStatusResponseSchema,
  );
  return projection(protobufValue(response.result));
}

export async function rebuildTimelineProjection(
  caseId: string,
  dataSourceId?: string,
): Promise<TimelineProjectionStatus> {
  const response = await apiClient.requestProto(
    COMMANDS.timeline.REBUILD_TIMELINE_PROJECTION,
    RebuildTimelineProjectionRequestSchema,
    { caseId, dataSourceId },
    RebuildTimelineProjectionResponseSchema,
  );
  return projection(protobufValue(response.result));
}

function projectionState(value: ProjectionState): TimelineProjectionStatus['state'] {
  switch (value) {
    case ProjectionState.COMPLETE:
      return 'complete';
    case ProjectionState.BUILDING:
      return 'building';
    case ProjectionState.DEFERRED:
      return 'deferred';
    default:
      throw new Error('Timeline projection state is invalid');
  }
}

function projection(value: ProjectionMessage): TimelineProjectionStatus {
  return {
    state: projectionState(value.state),
    sources: value.sources.map((source) => ({
      ...source,
      state: projectionState(source.state),
      insertedEvents: displayCount(source.insertedEvents),
      requiredBytes: source.requiredBytes === undefined ? undefined : displayCount(source.requiredBytes),
      availableBytes: source.availableBytes === undefined ? undefined : displayCount(source.availableBytes),
    })),
  };
}
