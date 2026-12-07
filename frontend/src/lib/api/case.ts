import {
  CaseMetrics,
  CaseSummary,
  DataSourceSummary,
  NestedEvidenceLineage,
  RecentCase,
  RecentObject,
} from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';
import type { EvidenceTask } from '@/types/evidenceTask';
import { protobufValue } from './protobuf';
import { sourceSummary } from './source-codec';
import type { SourceRevisionRef } from '@/gen/proto/meow/common/v1/identity_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import {
  GetNestedLineageRequestSchema,
  GetNestedLineageResponseSchema,
  MaterializeNestedRequestSchema,
} from '@/gen/proto/meow/nested/v1/nested_pb';
import { EvidenceTaskResponseSchema } from '@/gen/proto/meow/tasks/v1/tasks_pb';
import { evidenceTask } from './evidence-task-codec';
import {
  GetCaseMetricsRequestSchema,
  GetCaseMetricsResponseSchema,
  GetRecentObjectsRequestSchema,
  GetRecentObjectsResponseSchema,
  GetDataSourcesRequestSchema,
  GetDataSourcesResponseSchema,
  RenameDataSourceRequestSchema,
  RenameDataSourceResponseSchema,
} from '@/gen/proto/meow/sources/v1/sources_pb';
import {
  CloseCaseRequestSchema,
  CloseCaseResponseSchema,
  CreateCaseRequestSchema,
  CreateCaseResponseSchema,
  DeleteCaseRequestSchema,
  DeleteCaseResponseSchema,
  DeleteDataSourceRequestSchema,
  DeleteDataSourceResponseSchema,
  GetCurrentCaseRequestSchema,
  GetCurrentCaseResponseSchema,
  GetRecentCasesRequestSchema,
  GetRecentCasesResponseSchema,
  OpenCaseRequestSchema,
  OpenCaseResponseSchema,
  RemoveCaseFromListRequestSchema,
  RemoveCaseFromListResponseSchema,
} from '@/gen/proto/meow/cases/v1/lifecycle_pb';

export async function getCurrentCase(): Promise<CaseSummary | null> {
  const response = await apiClient.requestProto(
    COMMANDS.case.GET_CURRENT_CASE,
    GetCurrentCaseRequestSchema,
    {},
    GetCurrentCaseResponseSchema,
  );
  return protobufValue(response.result).current ?? null;
}

export async function getCaseMetrics(caseId: string): Promise<CaseMetrics> {
  const response = await apiClient.requestProto(
    COMMANDS.case.GET_CASE_METRICS,
    GetCaseMetricsRequestSchema,
    { caseId },
    GetCaseMetricsResponseSchema,
  );
  return protobufValue(response.result);
}

export async function getRecentObjects(caseId: string): Promise<RecentObject[]> {
  const response = await apiClient.requestProto(
    COMMANDS.case.GET_RECENT_OBJECTS,
    GetRecentObjectsRequestSchema,
    { caseId },
    GetRecentObjectsResponseSchema,
  );
  return protobufValue(response.result).items;
}

export async function getRecentCases(): Promise<RecentCase[]> {
  const response = await apiClient.requestProto(
    COMMANDS.case.GET_RECENT_CASES,
    GetRecentCasesRequestSchema,
    {},
    GetRecentCasesResponseSchema,
  );
  return protobufValue(response.result).items;
}

export async function getDataSources(caseId: string): Promise<DataSourceSummary[]> {
  const response = await apiClient.requestProto(
    COMMANDS.case.GET_DATA_SOURCES,
    GetDataSourcesRequestSchema,
    { caseId },
    GetDataSourcesResponseSchema,
  );
  return protobufValue(response.result).items.map(sourceSummary);
}

export async function getNestedEvidenceLineage(
  caseId: string,
  parentSource: SourceRevisionRef,
): Promise<NestedEvidenceLineage[]> {
  const response = await apiClient.requestProto(
    COMMANDS.case.GET_NESTED_EVIDENCE_LINEAGE,
    GetNestedLineageRequestSchema,
    { caseId, parentSource },
    GetNestedLineageResponseSchema,
  );
  return protobufValue(response.result).items;
}

export async function materializeNestedEvidence(caseId: string, fileRef: EvidenceRef): Promise<EvidenceTask> {
  const response = await apiClient.requestProto(
    COMMANDS.case.MATERIALIZE_NESTED_EVIDENCE,
    MaterializeNestedRequestSchema,
    { caseId, fileRef },
    EvidenceTaskResponseSchema,
  );
  return evidenceTask(protobufValue(response.result));
}

export async function createCase(caseRoot: string, name: string, examiner?: string): Promise<CaseSummary> {
  const response = await apiClient.requestProto(
    COMMANDS.case.CREATE_CASE,
    CreateCaseRequestSchema,
    { caseRoot, name, examiner },
    CreateCaseResponseSchema,
  );
  return protobufValue(response.result);
}

export async function openCase(caseRoot: string): Promise<CaseSummary> {
  const response = await apiClient.requestProto(
    COMMANDS.case.OPEN_CASE,
    OpenCaseRequestSchema,
    { caseRoot },
    OpenCaseResponseSchema,
  );
  return protobufValue(response.result);
}

export async function closeCase(caseId: string): Promise<void> {
  const response = await apiClient.requestProto(
    COMMANDS.case.CLOSE_CASE,
    CloseCaseRequestSchema,
    { caseId },
    CloseCaseResponseSchema,
  );
  protobufValue(response.result);
}

export async function renameDataSource(caseId: string, dataSourceId: string, name: string): Promise<void> {
  const response = await apiClient.requestProto(
    COMMANDS.case.RENAME_DATA_SOURCE,
    RenameDataSourceRequestSchema,
    { caseId, dataSourceId, name },
    RenameDataSourceResponseSchema,
  );
  protobufValue(response.result);
}

export async function deleteCase(caseRoot: string): Promise<void> {
  const response = await apiClient.requestProto(
    COMMANDS.case.DELETE_CASE,
    DeleteCaseRequestSchema,
    { caseRoot },
    DeleteCaseResponseSchema,
  );
  protobufValue(response.result);
}

export async function removeCaseFromList(caseRoot: string): Promise<void> {
  const response = await apiClient.requestProto(
    COMMANDS.case.REMOVE_CASE_FROM_LIST,
    RemoveCaseFromListRequestSchema,
    { caseRoot },
    RemoveCaseFromListResponseSchema,
  );
  protobufValue(response.result);
}

export async function deleteDataSource(caseId: string, dataSourceId: string): Promise<void> {
  const response = await apiClient.requestProto(
    COMMANDS.case.DELETE_DATA_SOURCE,
    DeleteDataSourceRequestSchema,
    { caseId, dataSourceId },
    DeleteDataSourceResponseSchema,
  );
  protobufValue(response.result);
}
