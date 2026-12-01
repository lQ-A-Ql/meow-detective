import type {
  StructureActivityPage,
  StructureReceipt,
  StructureReceiptRequest,
  StructureRunEventPage,
  StructureRunInput,
  StructureRunInputRequest,
  StructureRunPageRequest,
  StructureRunRequest,
  StructureRunSummary,
  StructureTargetPage,
} from '@/types/structureRun';
import { apiClient } from './client';
import { COMMANDS } from './commands';

export function getStructureRun(request: StructureRunRequest): Promise<StructureRunSummary> {
  return apiClient.request<StructureRunSummary>(COMMANDS.structureRuns.GET_RUN, { request });
}

export function listStructureTargets(request: StructureRunPageRequest): Promise<StructureTargetPage> {
  return apiClient.request<StructureTargetPage>(COMMANDS.structureRuns.LIST_TARGETS, { request });
}

export function listStructureActivities(request: StructureRunPageRequest): Promise<StructureActivityPage> {
  return apiClient.request<StructureActivityPage>(COMMANDS.structureRuns.LIST_ACTIVITIES, { request });
}

export function listStructureRunEvents(request: StructureRunPageRequest): Promise<StructureRunEventPage> {
  return apiClient.request<StructureRunEventPage>(COMMANDS.structureRuns.LIST_EVENTS, { request });
}

export function getStructureReceipt(request: StructureReceiptRequest): Promise<StructureReceipt> {
  return apiClient.request<StructureReceipt>(COMMANDS.structureRuns.GET_RECEIPT, { request });
}

export function getStructureRunInput(request: StructureRunInputRequest): Promise<StructureRunInput> {
  return apiClient.request<StructureRunInput>(COMMANDS.structureRuns.GET_INPUT, { request });
}
