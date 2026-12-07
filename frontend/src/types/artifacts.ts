import type {
  ArtifactRow as ArtifactMessage,
  FamilyCount as FamilyCountMessage,
} from '@/gen/proto/meow/artifacts/v1/artifacts_pb';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import type { ResultOrigin } from '@/gen/proto/meow/common/v1/result_pb';

export type ArtifactRow = Omit<ArtifactMessage, '$typeName' | 'attrs' | 'evidenceRef' | 'origin'> & {
  attrs: Record<string, unknown>;
  evidenceRef: EvidenceRef;
  origin: ResultOrigin;
};

export type FamilyCount = Omit<FamilyCountMessage, '$typeName' | 'count'> & {
  count: number;
};
