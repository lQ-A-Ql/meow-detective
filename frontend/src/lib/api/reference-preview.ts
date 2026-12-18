import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { analyzeImageSteg, closeFileHandle, getTextPreview, inspectNtfsFile, openFileHandle } from './files';

async function preview<T>(fileRef: EvidenceRef, read: (handleId: string) => Promise<T>): Promise<T> {
  const handle = await openFileHandle(fileRef);
  try {
    return await read(handle.handleId);
  } finally {
    await closeFileHandle(handle.handleId);
  }
}

export const textPreviewForReference = (fileRef: EvidenceRef, maxBytes?: number) =>
  preview(fileRef, (handleId) => getTextPreview(handleId, maxBytes));
export const imageStegForReference = (fileRef: EvidenceRef) => preview(fileRef, analyzeImageSteg);
export const ntfsForReference = (fileRef: EvidenceRef) => preview(fileRef, inspectNtfsFile);
