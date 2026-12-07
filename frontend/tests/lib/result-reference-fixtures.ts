import { create } from '@bufbuild/protobuf';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { ResultOriginSchema, ResultPublicationState } from '@/gen/proto/meow/common/v1/result_pb';

export function artifactReference(local = 'artifact-1', revision = 1n) {
  return create(EvidenceRefSchema, {
    target: {
      case: 'artifact',
      value: {
        generation: {
          sourceRevision: { caseId: 'case', sourceId: 'source', revision },
          generation: 'artifact-generation',
        },
        artifactId: local,
      },
    },
  });
}

export function timelineReference(local = 'event-1', revision = 1n) {
  return create(EvidenceRefSchema, {
    target: {
      case: 'timeline',
      value: {
        generation: {
          sourceRevision: { caseId: 'case', sourceId: 'source', revision },
          generation: 'timeline-generation',
        },
        timelineEventId: local,
      },
    },
  });
}

export function fileReference(local = 'file-1', revision = 1n) {
  return create(EvidenceRefSchema, {
    target: {
      case: 'file',
      value: {
        generation: {
          sourceRevision: { caseId: 'case', sourceId: 'source', revision },
          generation: 'catalog-generation',
        },
        fileEntryId: local,
      },
    },
  });
}

export function resultOrigin() {
  return create(ResultOriginSchema, {
    storageGeneration: 'source.fjall',
    recordRevision: 1n,
    publication: ResultPublicationState.UNCONFIRMED,
  });
}
