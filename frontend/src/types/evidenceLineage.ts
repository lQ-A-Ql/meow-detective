import type { MessageInitShape } from '@bufbuild/protobuf';
import type { ReadLineageRequestSchema } from '@/gen/proto/meow/lineage/v1/lineage_pb';
export type EvidenceLineageRequest = MessageInitShape<typeof ReadLineageRequestSchema>;
export type EvidenceLineageEntry = ReturnType<typeof import('@/lib/api/lineage-codec').entry>;
export type EvidenceLineagePage = ReturnType<typeof import('@/lib/api/lineage-codec').page>;
export type EvidenceLineageDirection = import('@/gen/proto/meow/lineage/v1/lineage_pb').Direction;
export type EvidenceLineageRelation = string;
export type EvidenceLineageStopReason = string;
