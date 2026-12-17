import { create } from 'zustand';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';
import { evidenceRecordId } from '@/lib/evidence-reference';

export interface FileSelectionReference {
  id: string;
  evidenceRef: EvidenceRef;
}

type SelectionState = {
  selectedDirectoryId?: string;
  selectedFileId?: string;
  selectedDirectoryReference?: FileSelectionReference;
  selectedFileReference?: FileSelectionReference;
  selectedSearchHitId?: string;
  selectedTimelineId?: string;
  selectedTimelineReference?: EvidenceRef;
  selectedArtifactFamily: string;
  selectedArtifactId?: string;
  selectedArtifactReference?: EvidenceRef;
  setSelectedDirectoryId: (id?: string) => void;
  selectFile: (reference?: FileSelectionReference) => void;
  setSelectedSearchHitId: (id?: string) => void;
  selectTimeline: (reference?: EvidenceRef) => void;
  setSelectedArtifactFamily: (family: string) => void;
  selectArtifact: (reference?: EvidenceRef) => void;
};

export const useSelectionStore = create<SelectionState>((set) => ({
  selectedDirectoryId: undefined,
  selectedFileId: undefined,
  selectedSearchHitId: undefined,
  selectedTimelineId: undefined,
  selectedArtifactFamily: 'LNK',
  selectedArtifactId: undefined,
  setSelectedDirectoryId: (id) =>
    set((current) => ({
      selectedDirectoryId: id,
      selectedDirectoryReference:
        current.selectedDirectoryReference?.id === id ? current.selectedDirectoryReference : undefined,
    })),
  selectFile: (reference) => {
    if (reference && reference.evidenceRef.target.case !== 'file') throw new Error('File reference is required');
    set({ selectedFileId: reference?.id, selectedFileReference: reference });
  },
  setSelectedSearchHitId: (id) => set({ selectedSearchHitId: id }),
  selectTimeline: (reference) =>
    set({
      selectedTimelineId: reference ? evidenceRecordId(reference) : undefined,
      selectedTimelineReference: reference,
    }),
  setSelectedArtifactFamily: (family) => set({ selectedArtifactFamily: family }),
  selectArtifact: (reference) => {
    if (reference && reference.target.case !== 'artifact') throw new Error('Artifact reference is required');
    set({
      selectedArtifactId: reference ? evidenceRecordId(reference) : undefined,
      selectedArtifactReference: reference,
    });
  },
}));
