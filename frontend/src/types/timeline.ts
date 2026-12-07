import type { TimelineEvent as TimelineMessage } from '@/gen/proto/meow/timeline/v1/timeline_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import type { ResultOrigin } from '@/gen/proto/meow/common/v1/result_pb';
import type {
  FacetCount,
  HistogramBucket,
  TimelineFacets as FacetsMessage,
  GetTimelineFacetsRequest,
} from '@/gen/proto/meow/timeline/facets/v1/facets_pb';
import type {
  SourceProjectionStatus,
  TimelineProjectionStatus as ProjectionMessage,
} from '@/gen/proto/meow/timeline/projection/v1/projection_pb';

export type TimelineEvent = Omit<TimelineMessage, '$typeName' | 'attrs' | 'evidenceRef' | 'origin'> & {
  attrs: Record<string, unknown>;
  evidenceRef: EvidenceRef;
  origin: ResultOrigin;
};

export type TimelineFacetsRequest = Omit<GetTimelineFacetsRequest, '$typeName' | 'caseId'>;

export type TimelineFacetCount = Omit<FacetCount, '$typeName' | 'count'> & {
  count: number;
};

export type TimelineHistogramBucket = Omit<HistogramBucket, '$typeName' | 'count'> & {
  count: number;
};

export type TimelineFacets = Omit<
  FacetsMessage,
  '$typeName' | 'totalEvents' | 'eventTypes' | 'dataSources' | 'histogram'
> & {
  totalEvents: number;
  eventTypes: TimelineFacetCount[];
  dataSources: TimelineFacetCount[];
  histogram: TimelineHistogramBucket[];
};

export type TimelineProjectionState = 'complete' | 'building' | 'deferred';

export type TimelineProjectionSourceStatus = Omit<
  SourceProjectionStatus,
  '$typeName' | 'state' | 'insertedEvents' | 'requiredBytes' | 'availableBytes'
> & {
  state: TimelineProjectionState;
  insertedEvents: number;
  requiredBytes?: number;
  availableBytes?: number;
};

export type TimelineProjectionStatus = Omit<ProjectionMessage, '$typeName' | 'state' | 'sources'> & {
  state: TimelineProjectionState;
  sources: TimelineProjectionSourceStatus[];
};
