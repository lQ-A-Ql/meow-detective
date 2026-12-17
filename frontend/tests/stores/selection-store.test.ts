import { beforeEach, describe, expect, it } from 'vitest';
import { useSelectionStore } from '@/stores/selection-store';
import { artifactReference, timelineReference } from '../lib/result-reference-fixtures';
import { fileReferenceMessage } from '../support/file-reference-message';

describe('selection-store', () => {
  beforeEach(() => {
    useSelectionStore.setState({
      selectedDirectoryId: undefined,
      selectedFileId: undefined,
      selectedFileReference: undefined,
      selectedSearchHitId: undefined,
      selectedTimelineId: undefined,
      selectedArtifactFamily: 'LNK',
      selectedArtifactId: undefined,
      selectedArtifactReference: undefined,
      selectedTimelineReference: undefined,
    });
  });

  it('initial state has null selections', () => {
    const state = useSelectionStore.getState();

    expect(state.selectedDirectoryId).toBeUndefined();
    expect(state.selectedFileId).toBeUndefined();
    expect(state.selectedSearchHitId).toBeUndefined();
    expect(state.selectedTimelineId).toBeUndefined();
    expect(state.selectedArtifactId).toBeUndefined();
  });

  it('selectFile stores the ID with its evidence identity', () => {
    const selection = { id: 'file-123', evidenceRef: fileReferenceMessage('file-123') };
    useSelectionStore.getState().selectFile(selection);
    expect(useSelectionStore.getState()).toMatchObject({
      selectedFileId: selection.id,
      selectedFileReference: selection,
    });
  });

  it('setSelectedArtifactFamily updates family', () => {
    expect(useSelectionStore.getState().selectedArtifactFamily).toBe('LNK');

    useSelectionStore.getState().setSelectedArtifactFamily('Prefetch');

    expect(useSelectionStore.getState().selectedArtifactFamily).toBe('Prefetch');
  });

  it('updates directory, search-hit, timeline and artifact selections independently', () => {
    const store = useSelectionStore.getState();

    store.setSelectedDirectoryId('dir-1');
    store.setSelectedSearchHitId('hit-1');
    store.selectTimeline(timelineReference());
    store.selectArtifact(artifactReference());

    expect(useSelectionStore.getState()).toMatchObject({
      selectedDirectoryId: 'dir-1',
      selectedSearchHitId: 'hit-1',
      selectedTimelineId: 'ds:source:event-1',
      selectedArtifactId: 'ds:source:artifact-1',
      selectedTimelineReference: timelineReference(),
      selectedArtifactReference: artifactReference(),
    });
  });

  it('clears every selection when passed undefined', () => {
    const store = useSelectionStore.getState();
    store.setSelectedDirectoryId('dir-1');
    store.selectFile({ id: 'file-1', evidenceRef: fileReferenceMessage('file-1') });
    store.setSelectedSearchHitId('hit-1');
    store.selectTimeline(timelineReference());
    store.selectArtifact(artifactReference());

    store.setSelectedDirectoryId(undefined);
    store.selectFile(undefined);
    store.setSelectedSearchHitId(undefined);
    store.selectTimeline(undefined);
    store.selectArtifact(undefined);

    expect(useSelectionStore.getState()).toMatchObject({
      selectedDirectoryId: undefined,
      selectedFileId: undefined,
      selectedFileReference: undefined,
      selectedSearchHitId: undefined,
      selectedTimelineId: undefined,
      selectedArtifactId: undefined,
      selectedArtifactReference: undefined,
      selectedTimelineReference: undefined,
    });
  });
});
