import { useCallback } from 'react';
import { useNavigate } from 'react-router';
import { useSelectionStore } from '@/stores/selection-store';
import type { TimelineEvent } from '@/types/models';
import { useFileNavigationStore } from '@/stores/file-navigation-store';
import { fileReferenceIdentity } from '@/lib/evidence-reference';

export function useTimelineSelectionModel() {
  const navigate = useNavigate();
  const selectedTimelineId = useSelectionStore((state) => state.selectedTimelineId);
  const selectedTimelineReference = useSelectionStore((state) => state.selectedTimelineReference);
  const selectTimeline = useSelectionStore((state) => state.selectTimeline);
  const selectArtifact = useSelectionStore((state) => state.selectArtifact);

  const eventLookupReference =
    selectedTimelineReference?.target.case === 'timeline' ? selectedTimelineReference : undefined;

  const jumpToSource = useCallback(
    (event?: TimelineEvent) => {
      const reference = event?.sourceRef;
      if (!reference) return;
      if (reference.target.case === 'artifact') {
        selectArtifact(reference);
        navigate('/artifacts');
        return;
      }

      useFileNavigationStore.getState().begin(fileReferenceIdentity(reference)[0], reference, 'external');
      navigate('/files');
    },
    [navigate, selectArtifact],
  );

  return {
    eventLookupReference,
    jumpToSource,
    selectedTimelineId,
    selectedTimelineReference,
    selectTimeline,
  };
}
