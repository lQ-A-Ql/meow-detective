import { act, renderHook } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { expect, it, vi } from 'vitest';
import type { FileEntryRow } from '@/types/models';
import { useSelectionStore } from '@/stores/selection-store';
import { useFileNavigationStore } from '@/stores/file-navigation-store';
import { useFileBrowserModel } from '@/features/files/use-file-browser-model';
import { fileReferenceMessage } from '../../support/file-reference-message';

const mocks = vi.hoisted(() => ({ pagination: vi.fn(), preview: vi.fn() }));
vi.mock('@/lib/query/case-session', () => ({
  useCurrentCase: () => ({ data: { id: 'case-1' } }),
  useDataSources: () => ({ data: [] }),
}));
vi.mock('@/features/capability', () => ({ useCapabilityMatrix: () => ({}), isSourceCapabilityEligible: () => true }));
vi.mock('@/features/files/hooks', () => ({
  useNtfsTechnicalFile: () => ({}),
  useFileJumpContext: () => ({}),
}));
vi.mock('@/features/files/hooks/use-file-pagination', () => ({ useFilePagination: mocks.pagination }));
vi.mock('@/features/files/hooks/use-file-preview', () => ({ useFilePreview: mocks.preview }));
vi.mock('@/features/files/hooks/use-file-tree', () => ({ useFileTree: () => ({ treeNodes: [] }) }));
vi.mock('@/features/files/hooks/use-image-steg', () => ({ useImageSteg: () => ({}) }));
vi.mock('@/features/files/hooks/use-bitlocker-volume', () => ({ useBitLockerVolumeModel: () => ({}) }));
vi.mock('@/features/files/hooks/use-file-extraction', () => ({ useFileExtractionModel: () => ({}) }));
vi.mock('@/features/files/hooks/use-nested-evidence-model', () => ({ useNestedEvidenceModel: () => ({}) }));
vi.mock('@/features/files/hooks/use-evidence-digest-model', () => ({ useEvidenceDigestModel: () => ({}) }));

const original: FileEntryRow = {
  id: 'file-1',
  path: '/evidence/file.txt',
  name: 'file.txt',
  entryType: 'file',
  size: 1n,
  deleted: false,
  hidden: false,
  system: false,
  readOnly: false,
  archive: false,
  encrypted: false,
  evidenceRef: fileReferenceMessage('file-1', 'case-1'),
};

it('does not preview a replacement page row until the new generation is explicitly selected', () => {
  const replacement = {
    ...original,
    evidenceRef: fileReferenceMessage('file-1', 'case-1', 'source-a', 1n, 'catalog-2'),
  };
  useSelectionStore.setState({ selectedFileId: original.id, selectedFileReference: original });
  mocks.pagination.mockReturnValue({ rows: [original], rowsReady: true });
  mocks.preview.mockReturnValue({});
  const { result, rerender, unmount } = renderHook(() => useFileBrowserModel(), { wrapper: MemoryRouter });

  try {
    expect(result.current.selectedFile).toBe(original);
    mocks.pagination.mockReturnValue({ rows: [replacement], rowsReady: true });
    rerender();
    expect(result.current.selectedFile).toBeUndefined();
    expect(result.current.selectedFileId).toBeUndefined();
    expect(result.current.previewError?.code).toBe('EVIDENCE_BINDING_CHANGED');
    expect(mocks.preview).not.toHaveBeenCalledWith(expect.objectContaining({ selectedFile: replacement }));
    expect(useSelectionStore.getState().selectedFileReference?.evidenceRef).toEqual(original.evidenceRef);

    act(() => result.current.activateEntry(replacement));
    expect(result.current.selectedFile).toBe(replacement);
    expect(result.current.previewError).toBeUndefined();
    expect(mocks.preview).toHaveBeenLastCalledWith(expect.objectContaining({ selectedFile: replacement }));
  } finally {
    unmount();
    useSelectionStore.setState({ selectedFileId: undefined, selectedFileReference: undefined });
    useFileNavigationStore.getState().cancel();
  }
});

it('publishes the file ID and EvidenceRef together when a different row is activated', () => {
  const next = {
    ...original,
    id: 'file-2',
    path: '/evidence/file-2.txt',
    name: 'file-2.txt',
    evidenceRef: fileReferenceMessage('file-2', 'case-1'),
  };
  useSelectionStore.setState({ selectedFileId: original.id, selectedFileReference: original });
  mocks.pagination.mockReturnValue({ rows: [original, next], rowsReady: true });
  mocks.preview.mockReturnValue({});
  const { result, unmount } = renderHook(() => useFileBrowserModel(), { wrapper: MemoryRouter });
  const observed = vi.fn();
  const stop = useSelectionStore.subscribe(({ selectedFileId, selectedFileReference }) =>
    observed(selectedFileId, selectedFileReference),
  );
  try {
    act(() => result.current.activateEntry(next));
    expect(observed.mock.calls).toEqual([[next.id, { id: next.id, evidenceRef: next.evidenceRef }]]);
    expect(result.current.selectedFile).toBe(next);
  } finally {
    stop();
    unmount();
    useSelectionStore.setState({ selectedFileId: undefined, selectedFileReference: undefined });
    useFileNavigationStore.getState().cancel();
  }
});
