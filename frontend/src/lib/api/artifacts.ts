import { ArtifactRow } from '@/types/models';
import { COMMANDS } from './commands';
import { apiClient } from './client';
import {
  GetArtifactFamiliesRequestSchema,
  GetArtifactFamiliesResponseSchema,
  GetArtifactRowsRequestSchema,
  GetArtifactRowsResponseSchema,
  GetArtifactByIdRequestSchema,
  GetArtifactByIdResponseSchema,
  GetArtifactFamilyCountsRequestSchema,
  GetArtifactFamilyCountsResponseSchema,
} from '@/gen/proto/meow/artifacts/v1/artifacts_pb';
import { attributeFields, displayCount } from './attributes-codec';
import { protobufValue } from './protobuf';
import { requireResultOrigin, requireResultReference, requireSourceReference } from './result-reference';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

export interface ArtifactPage {
  total: number;
  items: ArtifactRow[];
  nextCursor?: string;
}

export async function getArtifactFamilies(caseId: string): Promise<string[]> {
  const response = await apiClient.requestProto(
    COMMANDS.artifacts.GET_ARTIFACT_FAMILIES,
    GetArtifactFamiliesRequestSchema,
    { caseId },
    GetArtifactFamiliesResponseSchema,
  );
  return protobufValue(response.result).families;
}

export async function getArtifactRowsPage(
  caseId: string,
  family: string | undefined,
  cursor: string | undefined,
  limit: number,
): Promise<ArtifactPage> {
  const response = await apiClient.requestProto(
    COMMANDS.artifacts.GET_ARTIFACT_ROWS_REQUEST,
    GetArtifactRowsRequestSchema,
    { caseId, family, limit, cursor },
    GetArtifactRowsResponseSchema,
  );
  const page = protobufValue(response.result);
  return {
    total: displayCount(page.total),
    nextCursor: page.nextCursor,
    items: page.items.map((value) => ({
      ...value,
      attrs: attributeFields(value.attrs),
      evidenceRef: requireResultReference(value.evidenceRef, 'artifact'),
      origin: requireResultOrigin(value.origin),
      sourceRef: value.sourceRef ? requireSourceReference(value.sourceRef) : undefined,
    })),
  };
}

export async function getArtifactById(reference: EvidenceRef): Promise<ArtifactRow | null> {
  const response = await apiClient.requestProto(
    COMMANDS.artifacts.GET_ARTIFACT_BY_ID,
    GetArtifactByIdRequestSchema,
    { artifactRef: requireResultReference(reference, 'artifact') },
    GetArtifactByIdResponseSchema,
  );
  const value = protobufValue(response.result);
  return {
    ...value,
    attrs: attributeFields(value.attrs),
    evidenceRef: requireResultReference(value.evidenceRef, 'artifact'),
    origin: requireResultOrigin(value.origin),
    sourceRef: value.sourceRef ? requireSourceReference(value.sourceRef) : undefined,
  };
}

export async function getArtifactFamilyCounts(caseId: string): Promise<{ family: string; count: number }[]> {
  const response = await apiClient.requestProto(
    COMMANDS.artifacts.GET_ARTIFACT_FAMILY_COUNTS,
    GetArtifactFamilyCountsRequestSchema,
    { caseId },
    GetArtifactFamilyCountsResponseSchema,
  );
  return protobufValue(response.result).counts.map((value) => ({
    family: value.family,
    count: displayCount(value.count),
  }));
}
