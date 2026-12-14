import type { ImportDataSourceRequest, LocalDisk } from '@/types/models';
import type { StructureRunSubmissionResult } from '@/types/structureRun';
import {
  CancelImportRequestSchema,
  CancelImportResponseSchema,
  ImportDataSourceRequestSchema,
  ImportDataSourceResponseSchema,
  ListLocalDisksRequestSchema,
  ListLocalDisksResponseSchema,
  SourceKind,
  TargetPlatform,
} from '@/gen/proto/meow/imports/v1/imports_pb';
import { apiClient } from './client';
import { COMMANDS } from './commands';
import { protobufValue } from './protobuf';
import { runReference } from './source-codec';

export async function importDataSource(request: ImportDataSourceRequest): Promise<StructureRunSubmissionResult> {
  const response = await apiClient.requestProto(
    COMMANDS.files.IMPORT_DATA_SOURCE,
    ImportDataSourceRequestSchema,
    {
      clientRequestKey: request.clientRequestKey,
      caseId: request.caseId,
      sourcePath: request.sourcePath,
      sourceKind: {
        auto: SourceKind.AUTO,
        linuxEvidenceSet: SourceKind.LINUX_EVIDENCE_SET,
        localDisk: SourceKind.LOCAL_DISK,
      }[request.sourceKind ?? 'auto'],
      platform: { windows: TargetPlatform.WINDOWS, linux: TargetPlatform.LINUX, android: TargetPlatform.ANDROID }[
        request.platform
      ],
      profile: request.profile,
    },
    ImportDataSourceResponseSchema,
  );
  return runReference(protobufValue(response.result));
}

export async function cancelImport(jobId: string): Promise<boolean> {
  const response = await apiClient.requestProto(
    COMMANDS.files.CANCEL_IMPORT,
    CancelImportRequestSchema,
    { jobId },
    CancelImportResponseSchema,
  );
  return protobufValue(response.result).requested;
}

export async function listLocalDisks(): Promise<LocalDisk[]> {
  const response = await apiClient.requestProto(
    COMMANDS.files.LIST_LOCAL_DISKS,
    ListLocalDisksRequestSchema,
    {},
    ListLocalDisksResponseSchema,
  );
  return protobufValue(response.result).items;
}
