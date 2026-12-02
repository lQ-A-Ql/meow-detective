import type { StructureRunSummary } from '@/types/structureRun';
import type { StructureRunSignal } from '@/types/structureRunSignal';

export function mergeStructureRunSummary(previous: unknown, next: unknown): StructureRunSummary {
  const before = previous as StructureRunSummary | undefined;
  const incoming = next as StructureRunSummary;
  if (!before || before.runId !== incoming.runId) return incoming;
  if (incoming.attemptNumber < before.attemptNumber) return before;
  if (BigInt(incoming.eventSequence) < BigInt(before.eventSequence)) return before;
  return incoming;
}

export class StructureRunEventOrder {
  private sequence = 0n;
  private attemptNumber = 0;
  private attemptId?: string;

  constructor(
    private readonly caseId: string,
    private readonly runId: string,
  ) {}

  snapshot(summary: StructureRunSummary) {
    if (summary.runId !== this.runId) return;
    this.advance(summary.attemptNumber, summary.attemptId, BigInt(summary.eventSequence));
  }

  accept(signal: StructureRunSignal): boolean {
    if (signal.caseId !== this.caseId || signal.runId !== this.runId) return false;
    return this.advance(signal.attemptNumber, signal.attemptId, BigInt(signal.sequence));
  }

  private advance(attemptNumber: number, attemptId: string, sequence: bigint): boolean {
    if (attemptNumber < this.attemptNumber || sequence <= this.sequence) return false;
    if (attemptNumber === this.attemptNumber && this.attemptId && attemptId !== this.attemptId) return false;
    this.sequence = sequence;
    this.attemptNumber = attemptNumber;
    this.attemptId = attemptId;
    return true;
  }
}
