import type {
  AnalysisExtractionPageRequest,
  PluginExtractionRequest,
  EvtxEventPageRequest,
  PluginFamilyEntriesRequest,
} from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';
import { protobufValue } from './protobuf';
import { analysisProjection } from './analysis-projection';
import { sourceSummary } from './source-codec';
import type { ReceiptRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import {
  CaseRequestSchema,
  SourceRequestSchema,
  SourcePageRequestSchema,
} from '@/gen/proto/meow/analysis/v1/common_pb';
import { RunReferenceResponseSchema } from '@/gen/proto/meow/structure/v1/run_pb';
import { runReference } from './structure-codec';
import * as System from '@/gen/proto/meow/analysis/v1/system_pb';
import * as Registry from '@/gen/proto/meow/analysis/v1/registry_pb';
import * as Browser from '@/gen/proto/meow/analysis/v1/browser_pb';
import * as Email from '@/gen/proto/meow/analysis/v1/email_pb';
import * as Events from '@/gen/proto/meow/analysis/v1/events_pb';
import * as Linux from '@/gen/proto/meow/analysis/v1/linux_pb';
import * as Cluster from '@/gen/proto/meow/analysis/v1/cluster_pb';
import * as Governance from '@/gen/proto/meow/analysis/v1/governance_pb';
import * as Plugin from '@/gen/proto/meow/analysis/v1/plugin_pb';
import {
  GetFileClassificationBoardRequestSchema,
  GetFileClassificationBoardResponseSchema,
} from '@/gen/proto/meow/analysis/classification/v1/classification_pb';

function page(request: AnalysisExtractionPageRequest) {
  return {
    caseId: request.caseId,
    dataSourceId: request.dataSourceId,
    offset: request.offset ?? 0n,
    limit: request.limit ?? 200,
    result: request.result,
  };
}

export async function getSystemInfo(caseId: string, dataSourceId: string, result: ReceiptRef | undefined) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_SYSTEM_INFO,
    SourceRequestSchema,
    { caseId, dataSourceId, result },
    System.SystemInfoResponseSchema,
  );
  return analysisProjection(System.SystemInfoSchema, protobufValue(response.result));
}

export async function getKubernetesClusterSummary(caseId: string, dataSourceId: string) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_KUBERNETES_CLUSTER_SUMMARY,
    Cluster.KubernetesSourceRequestSchema,
    { caseId, dataSourceId },
    Cluster.KubernetesClusterSummaryResponseSchema,
  );
  return analysisProjection(Cluster.KubernetesClusterSummarySchema, protobufValue(response.result));
}

export async function getFileClassificationBoard(caseId: string, dataSourceId: string, magicLimit = 300) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_FILE_CLASSIFICATION_BOARD,
    GetFileClassificationBoardRequestSchema,
    { caseId, dataSourceId, sampleSize: magicLimit },
    GetFileClassificationBoardResponseSchema,
  );
  return protobufValue(response.result);
}

export async function getEvidenceClassificationSummary(
  caseId: string,
  dataSourceId: string,
  result: ReceiptRef | undefined,
) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_EVIDENCE_CLASSIFICATION_SUMMARY,
    SourceRequestSchema,
    { caseId, dataSourceId, result },
    System.EvidenceClassificationSummaryResponseSchema,
  );
  return analysisProjection(System.EvidenceClassificationSummarySchema, protobufValue(response.result));
}

export async function runPluginExtraction(request: PluginExtractionRequest) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.RUN_PLUGIN_EXTRACTION,
    Plugin.PluginRunRequestSchema,
    request,
    RunReferenceResponseSchema,
  );
  return runReference(protobufValue(response.result));
}

export async function getRegistryExtractionSummary(request: AnalysisExtractionPageRequest) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_REGISTRY_EXTRACTION_SUMMARY,
    SourcePageRequestSchema,
    page(request),
    Registry.RegistryExtractionSummaryResponseSchema,
  );
  return analysisProjection(Registry.RegistryExtractionSummarySchema, protobufValue(response.result));
}

export async function getRegistryStructuredSummary(
  caseId: string,
  dataSourceId: string,
  result: ReceiptRef | undefined,
) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_REGISTRY_STRUCTURED_SUMMARY,
    SourceRequestSchema,
    { caseId, dataSourceId, result },
    Registry.RegistryStructuredSummaryResponseSchema,
  );
  return analysisProjection(Registry.RegistryStructuredSummarySchema, protobufValue(response.result));
}

export async function getBrowserHistorySummary(request: AnalysisExtractionPageRequest) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_BROWSER_HISTORY_SUMMARY,
    SourcePageRequestSchema,
    page(request),
    Browser.BrowserHistorySummaryResponseSchema,
  );
  return analysisProjection(Browser.BrowserHistorySummarySchema, protobufValue(response.result));
}

export async function getEmailExtractionSummary(request: AnalysisExtractionPageRequest) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_EMAIL_EXTRACTION_SUMMARY,
    SourcePageRequestSchema,
    page(request),
    Email.EmailExtractionSummaryResponseSchema,
  );
  return analysisProjection(Email.EmailExtractionSummarySchema, protobufValue(response.result));
}

export async function getEvtxEventSummary(request: EvtxEventPageRequest) {
  const view =
    request.view &&
    {
      boot: Events.EvtxEventView.BOOT,
      logon: Events.EvtxEventView.LOGON,
      process: Events.EvtxEventView.PROCESS,
      account: Events.EvtxEventView.ACCOUNT,
      application: Events.EvtxEventView.APPLICATION,
    }[request.view];
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_EVTX_EVENT_SUMMARY,
    Events.EvtxEventRequestSchema,
    { ...page(request), view },
    Events.EvtxEventSummaryResponseSchema,
  );
  return analysisProjection(Events.EvtxEventSummarySchema, protobufValue(response.result));
}

export async function getLinuxArtifactSummary(request: AnalysisExtractionPageRequest) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_LINUX_ARTIFACT_SUMMARY,
    SourcePageRequestSchema,
    page(request),
    Linux.LinuxArtifactSummaryResponseSchema,
  );
  return analysisProjection(Linux.LinuxArtifactSummarySchema, protobufValue(response.result));
}

export async function getV3GovernanceSnapshot(caseId: string) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_V3_GOVERNANCE_SNAPSHOT,
    CaseRequestSchema,
    { caseId },
    Governance.GovernanceSnapshotResponseSchema,
  );
  return analysisProjection(Governance.GovernanceSnapshotSchema, protobufValue(response.result));
}

export async function getLinuxEvidenceSetSummary(caseId: string, importSetId: string) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_LINUX_EVIDENCE_SET_SUMMARY,
    Cluster.LinuxEvidenceSetRequestSchema,
    { caseId, importSetId },
    Cluster.LinuxEvidenceSetSummaryResponseSchema,
  );
  return analysisProjection(Cluster.LinuxEvidenceSetSummarySchema, protobufValue(response.result));
}

export async function listLinuxEvidenceSets(caseId: string) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.LIST_LINUX_EVIDENCE_SETS,
    CaseRequestSchema,
    { caseId },
    Cluster.LinuxEvidenceSetsResponseSchema,
  );
  return protobufValue(response.result).items.map((value) =>
    analysisProjection(Cluster.LinuxEvidenceSetListItemSchema, value),
  );
}

export async function getLinuxEvidenceEvents(caseId: string, importSetId: string, offset = 0n, limit = 100) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_LINUX_EVIDENCE_EVENTS,
    Events.LinuxEvidenceEventsRequestSchema,
    { caseId, importSetId, offset, limit },
    Events.LinuxEvidenceEventsResponseSchema,
  );
  return protobufValue(response.result).items.map((value) =>
    analysisProjection(Events.LinuxEvidenceEventSchema, value),
  );
}

export async function getAndroidDeviceInfo(caseId: string, dataSourceId: string, result: ReceiptRef | undefined) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_ANDROID_DEVICE_INFO,
    SourceRequestSchema,
    { caseId, dataSourceId, result },
    System.AndroidDeviceInfoResponseSchema,
  );
  return analysisProjection(System.AndroidDeviceInfoSchema, protobufValue(response.result));
}

export async function getAndroidPackageSummary(request: AnalysisExtractionPageRequest) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_ANDROID_PACKAGE_SUMMARY,
    SourcePageRequestSchema,
    page(request),
    System.AndroidPackageSummaryResponseSchema,
  );
  return analysisProjection(System.AndroidPackageSummarySchema, protobufValue(response.result));
}

export async function getCaseOverviewSnapshot(caseId: string) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_CASE_OVERVIEW_SNAPSHOT,
    CaseRequestSchema,
    { caseId },
    Governance.CaseOverviewResponseSchema,
  );
  const value = protobufValue(response.result);
  return {
    ...analysisProjection(Governance.CaseOverviewSchema, value),
    dataSources: value.dataSources.map(sourceSummary),
  };
}

export async function listPluginModules(caseId: string, dataSourceId: string, result: ReceiptRef | undefined) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.LIST_PLUGIN_MODULES,
    SourceRequestSchema,
    { caseId, dataSourceId, result },
    Plugin.PluginModulesResponseSchema,
  );
  return protobufValue(response.result).items.map((value) => analysisProjection(Plugin.PluginModuleSchema, value));
}

export async function getPluginFamilyEntries(request: PluginFamilyEntriesRequest) {
  const response = await apiClient.requestProto(
    COMMANDS.analysis.GET_PLUGIN_FAMILY_ENTRIES,
    Plugin.PluginFamilyRequestSchema,
    request,
    Plugin.PluginFamilyEntriesResponseSchema,
  );
  return analysisProjection(Plugin.PluginFamilyEntriesSchema, protobufValue(response.result));
}
