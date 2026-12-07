import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { evidenceRecordId, fileReferenceIdentity, sameFileReference } from '@/lib/evidence-reference';
import type { RegistryHiveSession, RegistryHiveView } from '@/types/registryBrowser';
import type { RegistryBrowserContext } from './types';

export function registryFileBelongsToContext(reference: EvidenceRef, context: RegistryBrowserContext): boolean {
  const [caseId, sourceId, revision] = fileReferenceIdentity(reference);
  return (
    caseId === context.caseId &&
    sourceId === context.dataSourceId &&
    revision === context.sourceRevision.revision.toString()
  );
}

export function registrySessionMatches(
  session: RegistryHiveSession,
  reference: EvidenceRef,
  context: RegistryBrowserContext,
  view: RegistryHiveView,
): boolean {
  const source = session.source;
  return (
    registryFileBelongsToContext(reference, context) &&
    sameFileReference(session.fileRef, reference) &&
    sameFileReference(session.hive.fileRef, reference) &&
    source.caseId === context.caseId &&
    source.dataSourceId === context.dataSourceId &&
    source.fileId === evidenceRecordId(reference) &&
    source.sourceRevision.caseId === context.caseId &&
    source.sourceRevision.sourceId === context.dataSourceId &&
    source.sourceRevision.revision === context.sourceRevision.revision &&
    source.inputFingerprint.length > 0 &&
    source.view === view
  );
}
