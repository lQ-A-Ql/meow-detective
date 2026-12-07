import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { ResultPublicationState, type ResultOrigin } from '@/gen/proto/meow/common/v1/result_pb';
import { evidenceReferenceIdentity } from '@/lib/evidence-reference';

export function requireResultReference(reference: EvidenceRef | undefined, kind: 'artifact' | 'timeline'): EvidenceRef {
  if (!reference || reference.target.case !== kind) throw new Error('Result evidence reference is required');
  const target = reference.target;
  if (target.case !== 'artifact' && target.case !== 'timeline') throw new Error('Result reference kind is invalid');
  const generation = target.value.generation;
  const source = generation?.sourceRevision;
  const localId = target.case === 'artifact' ? target.value.artifactId : target.value.timelineEventId;
  if (!generation?.generation || !source?.caseId || !source.sourceId || source.revision === 0n || !localId) {
    throw new Error('Result evidence reference is incomplete');
  }
  return reference;
}

export function requireSourceReference(reference: EvidenceRef): EvidenceRef {
  evidenceReferenceIdentity(reference);
  if (reference.target.case !== 'file' && reference.target.case !== 'artifact') {
    throw new Error('Result source reference kind is invalid');
  }
  return reference;
}

export function requireResultOrigin(origin: ResultOrigin | undefined): ResultOrigin {
  if (
    !origin?.storageGeneration ||
    (origin.publication !== ResultPublicationState.CONFIRMED &&
      origin.publication !== ResultPublicationState.UNCONFIRMED)
  ) {
    throw new Error('Result origin is required');
  }
  return origin;
}
