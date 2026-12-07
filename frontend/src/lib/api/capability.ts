import { COMMANDS } from './commands';
import { apiClient } from './client';
import { CapabilityKind, type CapabilityMatrix } from '@/types/models';
import {
  GetSourceCapabilitiesRequestSchema,
  CapabilityMatrixResponseSchema,
  SourceCapabilityRequestSchema,
  CancelSourceCapabilityResponseSchema,
} from '@/gen/proto/meow/capability/v1/capability_pb';
import { protobufValue } from './protobuf';

export async function getSourceCapabilities(caseId: string): Promise<CapabilityMatrix> {
  const response = await apiClient.requestProto(
    COMMANDS.capability.GET_SOURCE_CAPABILITIES,
    GetSourceCapabilitiesRequestSchema,
    { caseId },
    CapabilityMatrixResponseSchema,
  );
  return protobufValue(response.result);
}

export async function retrySourceCapability(
  caseId: string,
  dataSourceId: string,
  capability: CapabilityKind.TIMELINE | CapabilityKind.ARTIFACTS | CapabilityKind.SEARCH,
): Promise<CapabilityMatrix> {
  const response = await apiClient.requestProto(
    COMMANDS.capability.RETRY_SOURCE_CAPABILITY,
    SourceCapabilityRequestSchema,
    { caseId, dataSourceId, capability },
    CapabilityMatrixResponseSchema,
  );
  return protobufValue(response.result);
}

export async function cancelSourceCapability(
  caseId: string,
  dataSourceId: string,
  capability: CapabilityKind.TIMELINE | CapabilityKind.ARTIFACTS | CapabilityKind.SEARCH,
): Promise<void> {
  const response = await apiClient.requestProto(
    COMMANDS.capability.CANCEL_SOURCE_CAPABILITY,
    SourceCapabilityRequestSchema,
    { caseId, dataSourceId, capability },
    CancelSourceCapabilityResponseSchema,
  );
  protobufValue(response.result);
}
