import { create } from 'zustand';
import type { EvidenceRef } from '@/gen/proto/meow/evidence/v1/reference_pb';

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
  selectedArtifactFamily: string;
  selectedArtifactId?: string;
  setSelectedDirectoryId: (id?: string) => void;
  setSelectedFileId: (id?: string) => void;
  setSelectedSearchHitId: (id?: string) => void;
  setSelectedTimelineId: (id?: string) => void;
  setSelectedArtifactFamily: (family: string) => void;
  setSelectedArtifactId: (id?: string) => void;
};

export const useSelectionStore = create<SelectionState>((set) => ({
  selectedDirectoryId: undefined,
  selectedFileId: undefined,
  selectedSearchHitId: undefined,
  selectedTimelineId: undefined,
  selectedArtifactFamily: 'LNK',
  selectedArtifactId: undefined,
  setSelectedDirectoryId: (id) => set((current) => ({
    selectedDirectoryId: id,
    selectedDirectoryReference: current.selectedDirectoryReference?.id === id ? current.selectedDirectoryReference : undefined,
  })),
  setSelectedFileId: (id) => set((current) => ({
    selectedFileId: id,
    selectedFileReference: current.selectedFileReference?.id === id ? current.selectedFileReference : undefined,
  })),
  setSelectedSearchHitId: (id) => set({ selectedSearchHitId: id }),
  setSelectedTimelineId: (id) => set({ selectedTimelineId: id }),
  setSelectedArtifactFamily: (family) => set({ selectedArtifactFamily: family }),
  setSelectedArtifactId: (id) => set({ selectedArtifactId: id }),
}));
