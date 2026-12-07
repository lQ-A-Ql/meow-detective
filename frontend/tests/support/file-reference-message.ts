import { create } from '@bufbuild/protobuf';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';

export function fileReferenceMessage(
  fileEntryId: string,
  caseId = 'case-a',
  sourceId = 'source-a',
  revision = 1n,
  generation = 'catalog-1',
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
