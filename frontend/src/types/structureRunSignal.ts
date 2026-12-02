export type StructureRunSignalScope =
  | { kind: 'run' }
  | { kind: 'activity'; workKey: string; subjectId: string; targetId?: string }
  | { kind: 'target'; targetId: string };

export interface StructureRunSignal {
  caseId: string;
  runId: string;
  attemptId: string;
  attemptNumber: number;
  /** The existing persisted run-event sequence as decimal u64 text. */
  sequence: string;
  scope: StructureRunSignalScope;
}
