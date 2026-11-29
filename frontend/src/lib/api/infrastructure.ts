import type { InfrastructureGraph, StorageRangePlan, StorageRangePlanRequest } from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';

export async function getInfrastructureGraph(): Promise<InfrastructureGraph> {
  return apiClient.request(COMMANDS.infrastructure.GET_GRAPH);
}

export async function getStorageRangePlan(request: StorageRangePlanRequest): Promise<StorageRangePlan> {
  return apiClient.request(COMMANDS.infrastructure.GET_STORAGE_RANGE_PLAN, { request });
}
