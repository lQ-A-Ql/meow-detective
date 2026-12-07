import {
  AnalysisExtractionPageRequest,
  PluginExtractionRequest,
  AnalysisExtractionRun,
  AnalysisSystemInfo,
  AndroidDeviceInfo,
  AndroidPackageSummary,
  BrowserHistorySummary,
  CaseOverviewSnapshot,
  EmailExtractionSummary,
  EvtxEventSummary,
  EvtxEventPageRequest,
  EvidenceClassificationSummary,
  FileClassificationBoard,
  LinuxArtifactSummary,
  LinuxEvidenceSetSummary,
  LinuxEvidenceSetListItem,
  LinuxEvidenceEvent,
  PluginFamilyEntries,
  PluginFamilyEntriesRequest,
  PluginModule,
  RegistryExtractionSummary,
  RegistryStructuredSummary,
  V3GovernanceSnapshot,
} from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';
import { protobufValue } from './protobuf';
import {
  GetFileClassificationBoardRequestSchema, GetFileClassificationBoardResponseSchema,
} from '@/gen/proto/meow/analysis/classification/v1/classification_pb';

export async function getSystemInfo(dataSourceId: string): Promise<AnalysisSystemInfo> {
  return apiClient.request(COMMANDS.analysis.GET_SYSTEM_INFO, { request: { dataSourceId } });
}

export async function getFileClassificationBoard(
  dataSourceId: string,
  magicLimit = 300,
): Promise<FileClassificationBoard> {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_FILE_CLASSIFICATION_BOARD, GetFileClassificationBoardRequestSchema,
    { dataSourceId, sampleSize: magicLimit }, GetFileClassificationBoardResponseSchema,
  );
  return protobufValue(response.result);
}

export async function getEvidenceClassificationSummary(dataSourceId: string): Promise<EvidenceClassificationSummary> {
  return apiClient.request(COMMANDS.analysis.GET_EVIDENCE_CLASSIFICATION_SUMMARY, { request: { dataSourceId } });
}

export async function runPluginExtraction(request: PluginExtractionRequest): Promise<AnalysisExtractionRun> {
  return apiClient.request(COMMANDS.analysis.RUN_PLUGIN_EXTRACTION, { request });
}

export async function getRegistryExtractionSummary(
  request: AnalysisExtractionPageRequest,
): Promise<RegistryExtractionSummary> {
  return apiClient.request(COMMANDS.analysis.GET_REGISTRY_EXTRACTION_SUMMARY, { request });
}

export async function getRegistryStructuredSummary(dataSourceId: string): Promise<RegistryStructuredSummary> {
  return apiClient.request(COMMANDS.analysis.GET_REGISTRY_STRUCTURED_SUMMARY, { request: { dataSourceId } });
}

export async function getBrowserHistorySummary(request: AnalysisExtractionPageRequest): Promise<BrowserHistorySummary> {
  return apiClient.request(COMMANDS.analysis.GET_BROWSER_HISTORY_SUMMARY, { request });
}

export async function getEmailExtractionSummary(
  request: AnalysisExtractionPageRequest,
): Promise<EmailExtractionSummary> {
  return apiClient.request(COMMANDS.analysis.GET_EMAIL_EXTRACTION_SUMMARY, { request });
}

export async function getEvtxEventSummary(request: EvtxEventPageRequest): Promise<EvtxEventSummary> {
  return apiClient.request(COMMANDS.analysis.GET_EVTX_EVENT_SUMMARY, { request });
}

export async function getLinuxArtifactSummary(request: AnalysisExtractionPageRequest): Promise<LinuxArtifactSummary> {
  return apiClient.request(COMMANDS.analysis.GET_LINUX_ARTIFACT_SUMMARY, { request });
}

export async function getV3GovernanceSnapshot(): Promise<V3GovernanceSnapshot> {
  return apiClient.request(COMMANDS.analysis.GET_V3_GOVERNANCE_SNAPSHOT);
}

export async function getLinuxEvidenceSetSummary(importSetId: string): Promise<LinuxEvidenceSetSummary> {
  return apiClient.request(COMMANDS.analysis.GET_LINUX_EVIDENCE_SET_SUMMARY, {
    request: { importSetId },
  });
}

export async function listLinuxEvidenceSets(): Promise<LinuxEvidenceSetListItem[]> {
  return apiClient.request(COMMANDS.analysis.LIST_LINUX_EVIDENCE_SETS, { request: {} });
}

export async function getLinuxEvidenceEvents(
  importSetId: string,
  offset = 0,
  limit = 100,
): Promise<LinuxEvidenceEvent[]> {
  return apiClient.request(COMMANDS.analysis.GET_LINUX_EVIDENCE_EVENTS, {
    request: { importSetId, offset, limit },
  });
}

export async function getAndroidDeviceInfo(dataSourceId: string): Promise<AndroidDeviceInfo> {
  return apiClient.request(COMMANDS.analysis.GET_ANDROID_DEVICE_INFO, { request: { dataSourceId } });
}

export async function getAndroidPackageSummary(request: AnalysisExtractionPageRequest): Promise<AndroidPackageSummary> {
  return apiClient.request(COMMANDS.analysis.GET_ANDROID_PACKAGE_SUMMARY, { request });
}

export async function getCaseOverviewSnapshot(): Promise<CaseOverviewSnapshot> {
  return apiClient.request(COMMANDS.analysis.GET_CASE_OVERVIEW_SNAPSHOT);
}

export async function listPluginModules(dataSourceId: string): Promise<PluginModule[]> {
  return apiClient.request(COMMANDS.analysis.LIST_PLUGIN_MODULES, { request: { dataSourceId } });
}

export async function getPluginFamilyEntries(request: PluginFamilyEntriesRequest): Promise<PluginFamilyEntries> {
  return apiClient.request(COMMANDS.analysis.GET_PLUGIN_FAMILY_ENTRIES, { request });
}
