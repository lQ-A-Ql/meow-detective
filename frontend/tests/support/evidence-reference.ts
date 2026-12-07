import { create } from '@bufbuild/protobuf';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';

export function fileReference(
  sourceId: string,
  fileEntryId: string,
  caseId = 'case',
  revision = 1n,
  generation = 'catalog',
) {
  return create(EvidenceRefSchema, {
    target: {
      case: 'file',
      value: {
        generation: { sourceRevision: { caseId, sourceId, revision }, generation },
        fileEntryId,
      },
    },
  });
}
