import { create } from '@bufbuild/protobuf';
import { EvidenceTaskKind, EvidenceTaskState, type EvidenceTask as WireTask } from '@/gen/proto/meow/tasks/v1/tasks_pb';
import { EvidenceTaskRequestSchema } from '@/gen/proto/meow/tasks/request/v1/request_pb';
import type { EvidenceTaskResult as WireResult } from '@/gen/proto/meow/tasks/result/v1/result_pb';
import type { SourceRevisionRef } from '@/gen/proto/meow/common/v1/identity_pb';
import type { EvidenceTask, EvidenceTaskRequest, EvidenceTaskResult } from '@/types/evidenceTask';
import { nestedMaterialized } from './nested-codec';

export function taskRequest(request: EvidenceTaskRequest) {
  switch (request.kind) {
    case 'carvePng':
      return create(EvidenceTaskRequestSchema, { task: { case: 'carvePng', value: request.request } });
    case 'carveZip':
      return create(EvidenceTaskRequestSchema, { task: { case: 'carveZip', value: request.request } });
    case 'digest':
      return create(EvidenceTaskRequestSchema, { task: { case: 'digest', value: request.request } });
    case 'nestedImport':
      return create(EvidenceTaskRequestSchema, { task: { case: 'nestedImport', value: request.request } });
    case 'contentIndex':
      return create(EvidenceTaskRequestSchema, { task: { case: 'contentIndex', value: request.request } });
    case 'registrySearch':
      return create(EvidenceTaskRequestSchema, { task: { case: 'registrySearch', value: request.request } });
  }
}

export function evidenceTask(value: WireTask): EvidenceTask {
  const states = {
    [EvidenceTaskState.QUEUED]: 'queued',
    [EvidenceTaskState.RUNNING]: 'running',
    [EvidenceTaskState.CANCELLING]: 'cancelling',
    [EvidenceTaskState.COMPLETED]: 'completed',
    [EvidenceTaskState.FAILED]: 'failed',
    [EvidenceTaskState.CANCELLED]: 'cancelled',
  } as const;
  const kinds = {
    [EvidenceTaskKind.CARVE_PNG]: 'carvePng',
    [EvidenceTaskKind.CARVE_ZIP]: 'carveZip',
    [EvidenceTaskKind.DIGEST]: 'digest',
    [EvidenceTaskKind.NESTED_IMPORT]: 'nestedImport',
    [EvidenceTaskKind.CONTENT_INDEX]: 'contentIndex',
    [EvidenceTaskKind.REGISTRY_SEARCH]: 'registrySearch',
  } as const;
  const state = states[value.state as keyof typeof states];
  const kind = kinds[value.kind as keyof typeof kinds];
  const identity = value.input?.identity;
  const binding =
    identity?.case === 'source' || identity?.case === 'registrySession' ? identity.value.binding : undefined;
  if (!state || !kind || !binding?.capture?.source || binding.capture.source.caseId !== value.caseId) {
    throw new Error('Evidence task identity is incomplete');
  }
  const branch = value.result?.result;
  if (branch?.case && branch.case !== kind) throw new Error('Evidence task result kind does not match');
  const result = taskResult(value.result, binding.capture.source);
  return { ...value, wire: value, state, kind, result };
}

function taskResult(value: WireResult | undefined, source: SourceRevisionRef): EvidenceTaskResult | undefined {
  const branch = value?.result;
  switch (branch?.case) {
    case 'carvePng':
      return { kind: branch.case, result: branch.value };
    case 'carveZip':
      return { kind: branch.case, result: branch.value };
    case 'digest':
      return { kind: branch.case, result: branch.value };
    case 'nestedImport':
      return { kind: branch.case, result: nestedMaterialized(branch.value, source) };
    case 'contentIndex':
      return { kind: branch.case, result: branch.value };
    case 'registrySearch':
      return { kind: branch.case, result: branch.value };
  }
}
