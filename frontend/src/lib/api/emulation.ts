import { apiClient } from './client';
import { COMMANDS } from './commands';
import { protobufValue } from './protobuf';
import * as wire from '@/gen/proto/meow/emulation/v1/emulation_pb';
import type {
  PrepareEmulationRequest,
  EmulationBypassApplyRequest,
  EmulationOsdataCleanupRequest,
  EmulationLinuxBypassRequest,
  EmulationLinuxBypassInspectRequest,
} from '@/types/models';

export async function prepareEmulation(request: PrepareEmulationRequest) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.PREPARE,
        wire.PrepareRequestSchema,
        request,
        wire.SessionResponseSchema,
      )
    ).result,
  );
}
export async function getEmulationPreflight(caseId: string, dataSourceId: string) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.GET_PREFLIGHT,
        wire.SourceRequestSchema,
        { caseId, dataSourceId },
        wire.PreflightResponseSchema,
      )
    ).result,
  );
}
export async function getEmulationBypassAccounts(caseId: string, dataSourceId: string, partitionIndex: number) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.BYPASS_ACCOUNTS,
        wire.SourcePartitionRequestSchema,
        { caseId, dataSourceId, partitionIndex },
        wire.BypassAccountsResponseSchema,
      )
    ).result,
  ).items;
}
export async function getEmulationLinuxAccounts(caseId: string, dataSourceId: string, partitionIndex: number) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.LINUX_ACCOUNTS,
        wire.SourcePartitionRequestSchema,
        { caseId, dataSourceId, partitionIndex },
        wire.LinuxAccountsResponseSchema,
      )
    ).result,
  ).items;
}
export async function applyEmulationBypass(request: EmulationBypassApplyRequest) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.APPLY_BYPASS,
        wire.BypassRequestSchema,
        request,
        wire.BypassResponseSchema,
      )
    ).result,
  );
}
export async function cleanupEmulationOsdata(request: EmulationOsdataCleanupRequest) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.CLEANUP_OSDATA,
        wire.SessionPartitionRequestSchema,
        request,
        wire.OsdataCleanupResponseSchema,
      )
    ).result,
  );
}
export async function applyEmulationLinuxBypass(request: EmulationLinuxBypassRequest) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.APPLY_LINUX_BYPASS,
        wire.LinuxBypassRequestSchema,
        request,
        wire.LinuxBypassResponseSchema,
      )
    ).result,
  );
}
export async function inspectEmulationLinuxBypass(request: EmulationLinuxBypassInspectRequest) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.INSPECT_LINUX_BYPASS,
        wire.SessionPartitionRequestSchema,
        request,
        wire.LinuxBypassInspectionResponseSchema,
      )
    ).result,
  );
}
export async function launchEmulation(caseId: string, sessionId: string) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.LAUNCH,
        wire.SessionRequestSchema,
        { caseId, sessionId },
        wire.SessionResponseSchema,
      )
    ).result,
  );
}
export async function installEmulationEfiFallback(caseId: string, sessionId: string) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.INSTALL_EFI_FALLBACK,
        wire.SessionRequestSchema,
        { caseId, sessionId },
        wire.EfiFallbackResponseSchema,
      )
    ).result,
  );
}
export async function repairEmulationFsJournals(caseId: string, sessionId: string) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.REPAIR_FS_JOURNALS,
        wire.SessionRequestSchema,
        { caseId, sessionId },
        wire.FsRepairResponseSchema,
      )
    ).result,
  );
}
export async function getEmulationStatus(caseId: string, sessionId: string) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.GET_STATUS,
        wire.SessionRequestSchema,
        { caseId, sessionId },
        wire.SessionResponseSchema,
      )
    ).result,
  );
}
export async function listEmulationSessions(caseId: string) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.LIST_SESSIONS,
        wire.ListSessionsRequestSchema,
        { caseId },
        wire.ListSessionsResponseSchema,
      )
    ).result,
  ).items;
}
export async function releaseEmulation(caseId: string, sessionId: string) {
  return protobufValue(
    (
      await apiClient.requestProto(
        COMMANDS.emulation.RELEASE,
        wire.SessionRequestSchema,
        { caseId, sessionId },
        wire.SessionResponseSchema,
      )
    ).result,
  );
}
