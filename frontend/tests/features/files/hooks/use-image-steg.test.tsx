import type { ReactNode } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useImageSteg } from '@/features/files/hooks/use-image-steg';
import { imageStegForReference } from '@/lib/api/reference-preview';
import type { ImageStegReport } from '@/types/models';
import { fileReferenceMessage } from '../../../support/file-reference-message';

vi.mock('@/lib/api/reference-preview', () => ({
  imageStegForReference: vi.fn(),
}));

const clients: QueryClient[] = [];
function wrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  clients.push(client);
  return ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
}

function report(overrides: Partial<ImageStegReport> = {}): ImageStegReport {
  return {
    status: 'completed',
    format: 'png',
    width: 2,
    height: 1,
    planes: [],
    blocks: [],
    blocksScored: 0,
    blocksTotal: 0,
    warnings: [],
    ...overrides,
  };
}

beforeEach(() => {
  vi.mocked(imageStegForReference).mockReset();
});
afterEach(() => {
  cleanup();
  clients.splice(0).forEach((client) => client.clear());
});

describe('image steganalysis session query', () => {
  it('never analyzes on mount and only runs on explicit request', async () => {
    vi.mocked(imageStegForReference).mockResolvedValue(report());
    const fileRef = fileReferenceMessage('file-a');
    const hook = renderHook(() => useImageSteg('file-a', 'case-a', fileRef), { wrapper: wrapper() });
    expect(hook.result.current.running).toBe(false);
    expect(hook.result.current.report).toBeUndefined();
    expect(imageStegForReference).not.toHaveBeenCalled();

    act(() => hook.result.current.run());
    await waitFor(() => expect(hook.result.current.report?.status).toBe('completed'));
    expect(imageStegForReference).toHaveBeenCalledTimes(1);
    expect(imageStegForReference).toHaveBeenCalledWith(fileRef);
  });

  it('does nothing without a selected file', () => {
    const hook = renderHook(() => useImageSteg(undefined, 'case-a'), { wrapper: wrapper() });
    act(() => hook.result.current.run());
    expect(imageStegForReference).not.toHaveBeenCalled();
  });

  it('surfaces read failures and allows a retry', async () => {
    const failure = { code: 'IMAGE_STEG_FAILED', message: '读取失败', category: 'io', recoverable: true };
    vi.mocked(imageStegForReference).mockRejectedValueOnce(failure).mockResolvedValueOnce(report());
    const hook = renderHook(() => useImageSteg('file-a', 'case-a', fileReferenceMessage('file-a')), {
      wrapper: wrapper(),
    });

    act(() => hook.result.current.run());
    await waitFor(() => expect(hook.result.current.errorText).toBe('读取失败'));
    expect(hook.result.current.report).toBeUndefined();

    act(() => hook.result.current.run());
    await waitFor(() => expect(hook.result.current.report?.status).toBe('completed'));
    expect(hook.result.current.errorText).toBeUndefined();
    expect(imageStegForReference).toHaveBeenCalledTimes(2);
  });

  it.each([
    { fileId: 'file-b', fileRef: fileReferenceMessage('file-b') },
    { fileId: 'file-a', fileRef: fileReferenceMessage('file-a', 'case-a', 'source-a', 2n, 'catalog-2') },
  ])('drops the displayed result when the evidence reference changes to $fileId', async (next) => {
    vi.mocked(imageStegForReference).mockResolvedValueOnce(report({ dominantPlane: 'r' }));
    const hook = renderHook(({ fileId, fileRef }) => useImageSteg(fileId, 'case-a', fileRef), {
      initialProps: { fileId: 'file-a', fileRef: fileReferenceMessage('file-a') },
      wrapper: wrapper(),
    });
    act(() => hook.result.current.run());
    await waitFor(() => expect(hook.result.current.report?.dominantPlane).toBe('r'));

    hook.rerender(next);
    expect(hook.result.current.report).toBeUndefined();
    expect(hook.result.current.running).toBe(false);
    expect(imageStegForReference).toHaveBeenCalledTimes(1);
  });
});
