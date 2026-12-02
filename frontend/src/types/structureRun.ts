import type { StructureCoverageSummary } from './structureCoverage';
import type { StructureGoalResultRecordedEvent, StructureGoalSupportRecordedEvent } from './structureGoal';

/** Canonical decimal u64 text. Convert with BigInt only when arithmetic is required. */
export type StructureRunU64 = string;

/** Complete domain JSON text; preserve it without parsing through JavaScript numbers. */
export type StructureRunJson = string;

export type StructureRunState = 'queued' | 'running' | 'succeeded' | 'partial' | 'failed' | 'cancelled' | 'interrupted';

export type StructureActivityState =
  'pending' | 'ready' | 'admitted' | 'running' | 'succeeded' | 'failed' | 'blocked' | 'cancelled';

export type StructureTargetStatus =
  | 'verified'
  | 'partial'
  | 'needs_evidence'
  | 'unsupported_feature'
  | 'corrupt_metadata'
  | 'conflicted'
  | 'failed'
  | 'cancelled';

export interface StructureRunSubmission {
  submissionJson: StructureRunJson;
  clientRequestKey: string;
}

export interface StructureRunSubmissionResult {
  runId: string;
  attemptId: string;
  state: StructureRunState;
}

export interface StructureRunRequest {
  runId: string;
}

export interface StructureRunPageRequest {
  runId: string;
  cursor?: string;
  /** Inclusive range: 1..512. */
  limit: number;
  /** Inclusive range: 1..4194304 bytes. */
  pageBytes: number;
}

export type StructureRunScope = { kind: 'run' } | { kind: 'targets'; targetIds: string[] };

export interface StructureRunCancelRequest {
  runId: string;
  scope: StructureRunScope;
}

export interface StructureRunRetryRequest {
  runId: string;
  scope: StructureRunScope;
  clientRequestKey: string;
}

export interface StructureRunSummary {
  runId: string;
  attemptId: string;
  state: StructureRunState;
  attemptNumber: number;
  eventSequence: StructureRunU64;
  queryVersion: string;
  targetCount: StructureRunU64;
  activityCount: StructureRunU64;
  coverageJson?: StructureRunJson;
  planJson?: StructureRunJson;
  resultJson?: StructureRunJson;
}

export interface StructureTarget {
  targetId: string;
  status: StructureTargetStatus;
  coverageJson: StructureRunJson;
  coverageSummary: StructureCoverageSummary;
  lineageSubjects: StructureRunJson[];
  sourceLineageSubjects: StructureRunJson[];
  resultJson: StructureRunJson;
}

export interface StructureTargetPage {
  runId: string;
  attemptId: string;
  queryVersion: string;
  eventSequence: StructureRunU64;
  entries: StructureTarget[];
  nextCursor?: string;
}

export interface StructureActivity {
  workKey: string;
  attemptId: string;
  targetId: string;
  state: StructureActivityState;
  dependencies: string[];
  inputCapabilityIds: string[];
  planJson?: StructureRunJson;
  outputReceipt?: string;
  resultJson?: StructureRunJson;
  errorJson?: StructureRunJson;
}

export interface StructureActivityPage {
  runId: string;
  attemptId: string;
  queryVersion: string;
  eventSequence: StructureRunU64;
  entries: StructureActivity[];
  nextCursor?: string;
}

export type StructureRunEventPayload =
  | { kind: 'state_changed'; state: StructureRunState }
  | { kind: 'activity_registered'; workKey: string }
  | { kind: 'activity_state_changed'; workKey: string; state: StructureActivityState }
  | { kind: 'target_recorded'; targetId: string }
  | StructureGoalResultRecordedEvent
  | StructureGoalSupportRecordedEvent
  | { kind: 'checkpoint_saved'; workKey: string; checkpointId: string };

export interface StructureRunEvent {
  runId: string;
  attemptId: string;
  sequence: StructureRunU64;
  event: StructureRunEventPayload;
}

export interface StructureRunEventPage {
  runId: string;
  attemptId: string;
  queryVersion: string;
  eventSequence: StructureRunU64;
  entries: StructureRunEvent[];
  nextCursor?: string;
}

export interface StructureReceiptRequest {
  runId: string;
  attemptId: string;
  receiptId: string;
}

export interface StructureReceipt {
  runId: string;
  attemptId: string;
  receiptId: string;
  receiptJson: StructureRunJson;
}

export interface StructureRunInputRequest {
  runId: string;
  attemptId: string;
  ticketId: string;
}

export interface StructureRunInput {
  runId: string;
  attemptId: string;
  ticketId: string;
  workKey: string;
  inputSubjectId: string;
  definitionJson: StructureRunJson;
  resultJson: StructureRunJson;
}
