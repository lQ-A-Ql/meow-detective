import { useCallback } from 'react';
import { useNavigate } from 'react-router';
import { useSelectionStore } from '@/stores/selection-store';
import type { ArtifactRow } from '@/types/models';
import { useFileNavigationStore } from '@/stores/file-navigation-store';
import { fileReferenceIdentity } from '@/lib/evidence-reference';

export function useArtifactsSelectionModel() {
  const navigate = useNavigate();
  const selectedArtifactFamily = useSelectionStore((state) => state.selectedArtifactFamily);
  const setSelectedArtifactFamily = useSelectionStore((state) => state.setSelectedArtifactFamily);
  const selectedArtifactId = useSelectionStore((state) => state.selectedArtifactId);
  const selectedArtifactReference = useSelectionStore((state) => state.selectedArtifactReference);
  const selectArtifact = useSelectionStore((state) => state.selectArtifact);
  const selectTimeline = useSelectionStore((state) => state.selectTimeline);

  const openArtifactSource = useCallback(
    (artifact?: ArtifactRow) => {
      const reference = artifact?.sourceRef;
      if (!reference) return;
      useFileNavigationStore.getState().begin(fileReferenceIdentity(reference)[0], reference, 'external');
      navigate('/files');
    },
    [navigate],
  );

  const openArtifactTimeline = useCallback(
    (artifact?: ArtifactRow) => {
      if (!artifact?.sourceRef) return;
      selectTimeline(artifact.sourceRef);
      navigate('/timeline');
    },
    [navigate, selectTimeline],
  );

  return {
    openArtifactSource,
    openArtifactTimeline,
    selectedArtifactFamily,
    selectedArtifactId,
    selectedArtifactReference,
    setSelectedArtifactFamily,
    selectArtifact,
  };
}
