import type { EvidenceLineageRequest } from '@/types/evidenceLineage';
import { ReadLineageRequestSchema, ReadLineageResponseSchema } from '@/gen/proto/meow/lineage/v1/lineage_pb';
import { protobufValue } from './protobuf';
import { page } from './lineage-codec';
import { apiClient } from './client';
import { COMMANDS } from './commands';

export async function getEvidenceLineage(request: EvidenceLineageRequest) {
  return page(
    protobufValue(
      (
        await apiClient.requestProto(
          COMMANDS.evidenceLineage.GET,
          ReadLineageRequestSchema,
          request,
          ReadLineageResponseSchema,
        )
      ).result,
    ),
  );
}
