import type { CapabilityKind, CapabilityState } from '@/gen/proto/meow/capability/v1/capability_pb';

export {
  CapabilityKind,
  CapabilityState,
} from '@/gen/proto/meow/capability/v1/capability_pb';
export type {
  CapabilityProgress,
  CapabilityAttempt,
  SourceCapability,
  CapabilityMatrix,
} from '@/gen/proto/meow/capability/v1/capability_pb';

export interface CapabilityStatusChangedPayload {
  caseId?: string;
  dataSourceId?: string;
  capability?: CapabilityKind;
  state?: CapabilityState;
  revision?: bigint;
  attemptId?: string;
}

export interface CapabilityProgressPayload {
  caseId: string;
  dataSourceId: string;
  capability: CapabilityKind;
  done: bigint;
  total?: bigint;
  phase?: string;
  attemptId?: string;
}

export type CapabilityEventPayload = CapabilityStatusChangedPayload & Partial<CapabilityProgressPayload>;
