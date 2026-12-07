import { apiClient } from './client';
import { COMMANDS } from './commands';
import type { CarvedArtifactPage, CarvedRange, CarvedExport } from '@/types/carving';
import {
  ExportCarvedArtifactRequestSchema,
  ExportCarvedArtifactResponseSchema,
  ReadCarvedArtifactRangeRequestSchema,
  ReadCarvedArtifactRangeResponseSchema,
  SearchCarvedArtifactsRequestSchema,
  SearchCarvedArtifactsResponseSchema,
} from '@/gen/proto/meow/carving/actions/v1/actions_pb';
import { protobufValue } from './protobuf';

export function searchCarvedArtifacts(
  caseId: string,
  dataSourceId: string,
  query: string,
  cursor?: string,
): Promise<CarvedArtifactPage> {
  return apiClient
    .requestProto(
      COMMANDS.carving.SEARCH,
      SearchCarvedArtifactsRequestSchema,
      { caseId, dataSourceId, query, cursor },
      SearchCarvedArtifactsResponseSchema,
    )
    .then((response) => {
      const page = protobufValue(response.result);
      return {
        ...page,
        items: page.items.map((item) => ({
          ...item,
          sha256: Array.from(item.sha256, (byte) => byte.toString(16).padStart(2, '0')).join(''),
        })),
      };
    });
}
export function readCarvedArtifactRange(caseId: string, artifactId: string): Promise<CarvedRange> {
  return apiClient
    .requestProto(
      COMMANDS.carving.READ,
      ReadCarvedArtifactRangeRequestSchema,
      { caseId, artifactId, offset: 0n, length: 65536 },
      ReadCarvedArtifactRangeResponseSchema,
    )
    .then((response) => protobufValue(response.result));
}
export function exportCarvedArtifact(
  caseId: string,
  artifactId: string,
  destinationPath: string,
): Promise<CarvedExport> {
  return apiClient
    .requestProto(
      COMMANDS.carving.EXPORT,
      ExportCarvedArtifactRequestSchema,
      { caseId, artifactId, destinationPath },
      ExportCarvedArtifactResponseSchema,
    )
    .then((response) => protobufValue(response.result));
}
