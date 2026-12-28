import { create } from '@bufbuild/protobuf';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';
import { it, expect } from 'vitest';
import { filePreviewDialogProps } from '@/components/preview/file-preview-dialog-model';
import { useFileClassificationBoardModel } from '@/features/analysis/use-file-classification-board-model';
import { ClassifiedFileSchema } from '@/gen/proto/meow/analysis/classification/v1/classification_pb';
import { FileHandleSchema } from '@/gen/proto/meow/viewer/v1/viewer_pb';
import { fileReferenceKey } from '@/lib/evidence-reference';
import { fileReference } from '../../support/evidence-reference';

it('closes the classified preview on case change and rejects selection from the previous case', async () => {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  const current = ['case', 'current'];
  const evidenceRef = fileReference('src', 'file', 'a');
  const row = create(ClassifiedFileSchema, { name: 'picture.bin', magicType: 'PNG', evidenceRef });
  client.setQueryData(current, { id: 'a' });
  client.setQueryData(['files', 'handle', 'a', fileReferenceKey(evidenceRef)], create(FileHandleSchema));
  const { result, unmount } = renderHook(useFileClassificationBoardModel, {
    wrapper: ({ children }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
  });
  try {
    act(() => result.current.selectRow(row));
    expect(filePreviewDialogProps(result.current)).toMatchObject({ open: true, viewerTab: 'preview' });
    act(() => client.setQueryData(current, { id: 'b' }));
    await waitFor(() => expect(result.current.open).toBe(false));
    act(() => result.current.selectRow(row));
    expect(result.current.selectedFile).toBeUndefined();
    expect(result.current.selectedFileId).toBeUndefined();
    expect(client.getQueryState(['files', 'handle', 'b', fileReferenceKey(evidenceRef)])).toBeUndefined();
  } finally {
    unmount();
    client.clear();
  }
});
