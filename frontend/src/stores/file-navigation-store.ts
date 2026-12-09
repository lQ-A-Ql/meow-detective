import { create } from 'zustand';
import type { FileJumpContext } from '@/types/models';
import { useSelectionStore } from './selection-store';
import i18n from '@/i18n';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { fileReferenceIdentity, sameFileReference } from '@/lib/evidence-reference';

export interface FileNavigationRequest {
  caseId: string;
  fileRef: EvidenceRef;
  origin: 'external' | 'restore';
}

export interface PendingFileNavigation {
  request: FileNavigationRequest;
  context: FileJumpContext;
}

interface FileNavigationState {
  request?: FileNavigationRequest;
  pending?: PendingFileNavigation;
  begin: (caseId: string, fileRef: EvidenceRef, origin: FileNavigationRequest['origin']) => FileNavigationRequest;
  resolve: (request: FileNavigationRequest, context: FileJumpContext) => boolean;
  consume: (pending: PendingFileNavigation) => void;
  cancel: () => void;
}

export const useFileNavigationStore = create<FileNavigationState>((set, get) => ({
  begin(caseId, fileRef, origin) {
    if (fileReferenceIdentity(fileRef)[0] !== caseId) throw new Error(i18n.t('fileBrowser.navigationTargetMismatch'));
    const request = { caseId, fileRef, origin };
    set({ request, pending: undefined });
    return request;
  },
  resolve(request, context) {
    if (get().request !== request) return false;
    if (!sameFileReference(context.target.evidenceRef, request.fileRef))
      throw new Error(i18n.t('fileBrowser.navigationTargetMismatch'));
    useSelectionStore.setState({
      selectedDirectoryId: context.directory.id,
      selectedFileId: context.target.entryType === 'file' ? context.target.id : undefined,
      selectedDirectoryReference: { id: context.directory.id, evidenceRef: context.directory.evidenceRef },
      selectedFileReference:
        context.target.entryType === 'file'
          ? { id: context.target.id, evidenceRef: context.target.evidenceRef }
          : undefined,
    });
    set({ pending: { request, context } });
    return true;
  },
  consume(pending) {
    if (get().pending === pending) set({ request: undefined, pending: undefined });
  },
  cancel() {
    set({ request: undefined, pending: undefined });
  },
}));
