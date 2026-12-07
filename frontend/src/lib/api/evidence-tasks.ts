import { apiClient } from './client';
import { COMMANDS } from './commands';
import { protobufValue } from './protobuf';
import { evidenceTask, taskRequest } from './evidence-task-codec';
import type { ContentIndexCoverage, EvidenceTask, EvidenceTaskRequest } from '@/types/evidenceTask';
import type { SourceRevisionRef } from '@/gen/proto/meow/common/v1/identity_pb';
import {
  StartEvidenceTaskRequestSchema,
  EvidenceTaskRequestByIdSchema,
} from '@/gen/proto/meow/tasks/request/v1/request_pb';
import { EvidenceTaskResponseSchema } from '@/gen/proto/meow/tasks/v1/tasks_pb';
import {
  ContentIndexCoverageRequestSchema,
  ContentIndexCoverageResponseSchema,
} from '@/gen/proto/meow/content/index/v1/index_pb';

export async function startEvidenceTask(caseId: string, request: EvidenceTaskRequest): Promise<EvidenceTask> {
  const response = await apiClient.requestProto(
    COMMANDS.evidenceTasks.START,
    StartEvidenceTaskRequestSchema,
    { caseId, request: taskRequest(request) },
    EvidenceTaskResponseSchema,
  );
  return evidenceTask(protobufValue(response.result));
}

export async function getEvidenceTask(caseId: string, taskId: string): Promise<EvidenceTask> {
  const response = await apiClient.requestProto(
    COMMANDS.evidenceTasks.GET,
    EvidenceTaskRequestByIdSchema,
    { caseId, taskId },
    EvidenceTaskResponseSchema,
  );
  return evidenceTask(protobufValue(response.result));
}

export async function cancelEvidenceTask(caseId: string, taskId: string): Promise<EvidenceTask> {
  const response = await apiClient.requestProto(
    COMMANDS.evidenceTasks.CANCEL,
    EvidenceTaskRequestByIdSchema,
    { caseId, taskId },
    EvidenceTaskResponseSchema,
  );
  return evidenceTask(protobufValue(response.result));
}

export async function getContentIndexCoverage(
  caseId: string,
  sourceRevision: SourceRevisionRef,
): Promise<ContentIndexCoverage> {
  const response = await apiClient.requestProto(
    COMMANDS.evidenceTasks.COVERAGE,
    ContentIndexCoverageRequestSchema,
    { caseId, sourceRevision },
    ContentIndexCoverageResponseSchema,
  );
  const value = protobufValue(response.result);
  if (!value.summary || !value.binding) throw new Error('Content index coverage is incomplete');
  return { ...value, summary: value.summary };
}
