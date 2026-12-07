import type { EvidenceTask as WireTask } from '@/gen/proto/meow/tasks/v1/tasks_pb';
import type { EvidenceTaskRequest as WireRequest } from '@/gen/proto/meow/tasks/request/v1/request_pb';
import type { EvidenceTaskResult as WireResult } from '@/gen/proto/meow/tasks/result/v1/result_pb';
import type { NestedEvidenceMaterialized } from './dataSource';

type RequestBranch = Exclude<WireRequest['task'], { case: undefined }>;
type ResultBranch = Exclude<WireResult['result'], { case: undefined }>;
export type EvidenceTaskRequest = RequestBranch extends infer Branch
  ? Branch extends { case: infer Kind; value: infer Value }
    ? { kind: Kind; request: Value }
    : never
  : never;
export type EvidenceTaskResult = ResultBranch extends infer Branch
  ? Branch extends { case: infer Kind; value: infer Value }
    ? { kind: Kind; result: Kind extends 'nestedImport' ? NestedEvidenceMaterialized : Value }
    : never
  : never;
export type RegistrySearchTaskRequest = Extract<EvidenceTaskRequest, { kind: 'registrySearch' }>;
export type ContentIndexSummary = import('@/gen/proto/meow/content/index/v1/index_pb').ContentIndexSummary;
export type ContentIndexCoverage = Omit<
  import('@/gen/proto/meow/content/index/v1/index_pb').ContentIndexCoverage,
  'summary'
> & {
  summary: ContentIndexSummary;
};
export type EvidenceTask = Omit<WireTask, 'kind' | 'state' | 'result'> & {
  wire: WireTask;
  kind: EvidenceTaskRequest['kind'];
  state: 'queued' | 'running' | 'cancelling' | 'completed' | 'failed' | 'cancelled';
  result?: EvidenceTaskResult;
};
