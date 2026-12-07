import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

export function evidenceReferenceIdentity(reference: EvidenceRef): readonly string[] {
  const target = reference.target;
  if (target.case !== 'file' && target.case !== 'artifact' && target.case !== 'timeline') {
    throw new Error('Evidence reference is required');
  }
  const generation = target.value.generation;
  const source = generation?.sourceRevision;
  const localId =
    target.case === 'file'
      ? target.value.fileEntryId
      : target.case === 'artifact'
        ? target.value.artifactId
        : target.value.timelineEventId;
  if (!generation?.generation || !source?.caseId || !source.sourceId || source.revision === 0n || !localId) {
    throw new Error('Evidence reference is incomplete');
  }
  return [source.caseId, source.sourceId, source.revision.toString(), generation.generation, target.case, localId];
}

export function evidenceReferenceKey(reference: EvidenceRef | undefined): string {
  return reference ? JSON.stringify(evidenceReferenceIdentity(reference)) : '';
}

export function evidenceRecordId(reference: EvidenceRef): string {
  const identity = evidenceReferenceIdentity(reference);
  return `ds:${identity[1]}:${identity[5]}`;
}

export function sameEvidenceReference(left: EvidenceRef, right: EvidenceRef): boolean {
  const expected = evidenceReferenceIdentity(left);
  const actual = evidenceReferenceIdentity(right);
  return expected.every((value, index) => value === actual[index]);
}

export function fileReferenceIdentity(reference: EvidenceRef): readonly string[] {
  if (reference.target.case !== 'file') throw new Error('File evidence reference is required');
  const file = reference.target.value;
  const generation = file.generation;
  const source = generation?.sourceRevision;
  if (
    !generation ||
    !source ||
    !source.caseId ||
    !source.sourceId ||
    source.revision === 0n ||
    !generation.generation ||
    !file.fileEntryId
  ) {
    throw new Error('File evidence reference is incomplete');
  }
  return [source.caseId, source.sourceId, source.revision.toString(), generation.generation, file.fileEntryId];
}

export function requireFileReference(reference: EvidenceRef | undefined): EvidenceRef {
  if (!reference) throw new Error('File evidence reference is required');
  fileReferenceIdentity(reference);
  return reference;
}

export function fileReferenceKey(reference: EvidenceRef | undefined): string {
  return reference ? JSON.stringify(fileReferenceIdentity(reference)) : '';
}

export function sameFileReference(left: EvidenceRef, right: EvidenceRef): boolean {
  const expected = fileReferenceIdentity(left);
  const actual = fileReferenceIdentity(right);
  return expected.every((value, index) => value === actual[index]);
}
