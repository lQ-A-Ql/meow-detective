import type {
  DeletedRecoveryContentRange,
  DeletedRecoveryExport,
  DeletedRecoveryHashSearch,
  DeletedRecoveryPage,
  DeletedRecoveryRun,
} from '@/types/models';
import {
  ExportDeletedRecoveryRequestSchema,
  ExportDeletedRecoveryResponseSchema,
  ListDeletedRecoveriesRequestSchema,
  ListDeletedRecoveriesResponseSchema,
  ReadDeletedRecoveryRangeRequestSchema,
  ReadDeletedRecoveryRangeResponseSchema,
  RunDeletedRecoveryRequestSchema,
  RunDeletedRecoveryResponseSchema,
  SearchDeletedRecoveriesByHashRequestSchema,
  SearchDeletedRecoveriesByHashResponseSchema,
} from '@/gen/proto/meow/recovery/deleted/v1/deleted_pb';
import { apiClient } from './client';
import { COMMANDS } from './commands';
import { protobufValue } from './protobuf';
import { recoveryHashSearch, recoveryPage, recoveryRun } from './recovery-codec';

export async function listDeletedRecoveries(
  caseId: string,
  dataSourceId: string,
  partitionIndex: number,
  offset = 0n,
  limit = 100,
): Promise<DeletedRecoveryPage> {
  const response = await apiClient.requestProto(
    COMMANDS.files.LIST_DELETED_RECOVERIES,
    ListDeletedRecoveriesRequestSchema,
    { caseId, dataSourceId, partitionIndex, offset, limit },
    ListDeletedRecoveriesResponseSchema,
  );
  return recoveryPage(protobufValue(response.result));
}

export async function runDeletedRecovery(
  caseId: string,
  dataSourceId: string,
  partitionIndex?: number,
): Promise<DeletedRecoveryRun> {
  const response = await apiClient.requestProto(
    COMMANDS.files.RUN_DELETED_RECOVERY,
    RunDeletedRecoveryRequestSchema,
    { caseId, dataSourceId, partitionIndex },
    RunDeletedRecoveryResponseSchema,
  );
  return recoveryRun(protobufValue(response.result));
}

export async function searchDeletedRecoveriesByHash(
  caseId: string,
  dataSourceId: string,
  hash: string,
): Promise<DeletedRecoveryHashSearch> {
  const response = await apiClient.requestProto(
    COMMANDS.files.SEARCH_DELETED_RECOVERIES_BY_HASH,
    SearchDeletedRecoveriesByHashRequestSchema,
    { caseId, dataSourceId, hash },
    SearchDeletedRecoveriesByHashResponseSchema,
  );
  return recoveryHashSearch(protobufValue(response.result));
}

export async function readDeletedRecoveryRange(
  caseId: string,
  dataSourceId: string,
  recoveryId: string,
  offset: bigint,
  length: number,
): Promise<DeletedRecoveryContentRange> {
  const response = await apiClient.requestProto(
    COMMANDS.files.READ_DELETED_RECOVERY_RANGE,
    ReadDeletedRecoveryRangeRequestSchema,
    { caseId, dataSourceId, recoveryId, offset, length },
    ReadDeletedRecoveryRangeResponseSchema,
  );
  return protobufValue(response.result);
}

export async function exportDeletedRecovery(
  caseId: string,
  dataSourceId: string,
  recoveryId: string,
  destinationPath: string,
  overwrite = false,
): Promise<DeletedRecoveryExport> {
  const response = await apiClient.requestProto(
    COMMANDS.files.EXPORT_DELETED_RECOVERY,
    ExportDeletedRecoveryRequestSchema,
    { caseId, dataSourceId, recoveryId, destinationPath, overwrite },
    ExportDeletedRecoveryResponseSchema,
  );
  return protobufValue(response.result);
}
