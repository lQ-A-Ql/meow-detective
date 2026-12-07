import type { ReactNode } from 'react';
import { StrictMode, useState } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useFileDigest } from '@/features/files/hooks/use-file-digest';
import { calculateEvidenceDigest } from '@/lib/api/digest';
import type { DigestAlgorithm } from '@/types/digest';
import { create } from '@bufbuild/protobuf';
import { EvidenceRefSchema } from '@/gen/proto/meow/evidence/v1/reference_pb';
import {
  DigestAlgorithm as WireDigestAlgorithm,
  DigestScope,
  DigestStatus,
  EvidenceDigestSchema,
  type EvidenceDigest,
} from '@/gen/proto/meow/digest/v1/digest_pb';

vi.mock('@/lib/api/digest', () => ({ calculateEvidenceDigest: vi.fn() }));
const clients: QueryClient[] = [];
const fileRef = create(EvidenceRefSchema, {
  target: {
    case: 'file',
    value: {
      generation: {
        sourceRevision: { caseId: 'case-a', sourceId: 'source-a', revision: 1n },
        generation: 'catalog',
      },
      fileEntryId: 'mft:0:42',
    },
  },
});
const target = { caseId: 'case-a', fileId: 'ds:source-a:mft:0:42', fileRef, available: true };
const algorithms: Record<DigestAlgorithm, WireDigestAlgorithm> = {
  md5: WireDigestAlgorithm.MD5,
  sha1: WireDigestAlgorithm.SHA1,
  sha256: WireDigestAlgorithm.SHA256,
  sm3: WireDigestAlgorithm.SM3,
};
const digest = create(EvidenceDigestSchema, {
  scope: DigestScope.FILE,
  algorithm: WireDigestAlgorithm.SHA256,
  value: 'a'.repeat(64),
  byteLength: 3n,
  status: DigestStatus.COMPLETED,
});

function Wrapper({ children }: { children: ReactNode }) {
  const [client] = useState(() => {
    const created = new QueryClient({ defaultOptions: { mutations: { retry: false } } });
    clients.push(created);
    return created;
  });
  return (
    <StrictMode>
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    </StrictMode>
  );
}

function deferred() {
  let resolve!: (value: EvidenceDigest) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<EvidenceDigest>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  vi.mocked(calculateEvidenceDigest).mockReset();
});
afterEach(() => {
  cleanup();
  clients.splice(0).forEach((client) => client.clear());
});

describe('file digest identity', () => {
  it.each<DigestAlgorithm>(['md5', 'sha1', 'sha256', 'sm3'])(
    'keeps the %s request bound to the clicked file',
    async (algorithm) => {
      vi.mocked(calculateEvidenceDigest).mockResolvedValue({ ...digest, algorithm: algorithms[algorithm] });
      const hook = renderHook((props) => useFileDigest(props), { initialProps: target, wrapper: Wrapper });
      act(() => hook.result.current.mutate(algorithm));
      await waitFor(() => expect(hook.result.current.data?.algorithm).toBe(algorithms[algorithm]));
      expect(calculateEvidenceDigest).toHaveBeenCalledWith(
        target.caseId,
        expect.objectContaining({
          target: { case: 'file', value: fileRef },
          algorithm: algorithms[algorithm],
        }),
      );
    },
  );

  it('clears a completed result when a different file is selected', async () => {
    vi.mocked(calculateEvidenceDigest).mockResolvedValue(digest);
    const hook = renderHook((props) => useFileDigest(props), { initialProps: target, wrapper: Wrapper });
    act(() => hook.result.current.mutate('sha256'));
    await waitFor(() => expect(hook.result.current.data).toEqual(digest));
    hook.rerender({ ...target, fileId: 'ds:source-a:mft:0:43' });
    expect(hook.result.current.data).toBeUndefined();
    expect(hook.result.current.isPending).toBe(false);
  });

  it.each(['success', 'error'] as const)('does not project a late %s from file A onto B', async (outcome) => {
    const pending = deferred();
    vi.mocked(calculateEvidenceDigest).mockReturnValue(pending.promise);
    const hook = renderHook((props) => useFileDigest(props), { initialProps: target, wrapper: Wrapper });
    act(() => hook.result.current.mutate('sha256'));
    await waitFor(() => expect(hook.result.current.isPending).toBe(true));
    hook.rerender({ ...target, fileId: 'ds:source-a:mft:0:43' });
    await act(async () => {
      if (outcome === 'success') pending.resolve(digest);
      else pending.reject({ code: 'read', message: 'File A failed', category: 'io' });
    });
    expect(hook.result.current.data).toBeUndefined();
    expect(hook.result.current.errorText).toBeUndefined();
    expect(hook.result.current.isPending).toBe(false);
  });

  it('rejects the first selection of A after A to B to A', async () => {
    const pending = deferred();
    vi.mocked(calculateEvidenceDigest).mockReturnValue(pending.promise);
    const hook = renderHook((props) => useFileDigest(props), { initialProps: target, wrapper: Wrapper });
    act(() => hook.result.current.mutate('sha256'));
    hook.rerender({ ...target, fileId: 'ds:source-a:mft:0:43' });
    hook.rerender(target);
    await act(async () => pending.resolve(digest));
    expect(hook.result.current.data).toBeUndefined();
    expect(hook.result.current.isPending).toBe(false);
  });

  it('isolates identical file IDs in different cases', async () => {
    vi.mocked(calculateEvidenceDigest).mockResolvedValue(digest);
    const hook = renderHook((props) => useFileDigest(props), { initialProps: target, wrapper: Wrapper });
    act(() => hook.result.current.mutate('sha256'));
    await waitFor(() => expect(hook.result.current.data).toEqual(digest));
    hook.rerender({ ...target, caseId: 'case-b' });
    expect(hook.result.current.data).toBeUndefined();
  });

  it('keeps the newest attempt when older work completes last', async () => {
    const old = deferred();
    const fresh = deferred();
    vi.mocked(calculateEvidenceDigest).mockReturnValueOnce(old.promise).mockReturnValueOnce(fresh.promise);
    const hook = renderHook((props) => useFileDigest(props), { initialProps: target, wrapper: Wrapper });
    act(() => hook.result.current.mutate('sha256'));
    act(() => hook.result.current.mutate('sha1'));
    const latest = { ...digest, algorithm: WireDigestAlgorithm.SHA1, value: 'b'.repeat(40) };
    await act(async () => fresh.resolve(latest));
    await waitFor(() => expect(hook.result.current.data).toEqual(latest));
    await act(async () => old.resolve(digest));
    expect(hook.result.current.data).toEqual(latest);
  });

  it.each([
    { ...target, caseId: undefined },
    { ...target, fileId: undefined },
    { ...target, available: false },
  ])('does not call the API for an unavailable target', (props) => {
    const hook = renderHook(() => useFileDigest(props), { wrapper: Wrapper });
    act(() => hook.result.current.mutate('sha256'));
    expect(hook.result.current.available).toBe(false);
    expect(calculateEvidenceDigest).not.toHaveBeenCalled();
  });

  it('uses the shared typed error adapter and clears errors on selection changes', async () => {
    vi.mocked(calculateEvidenceDigest).mockRejectedValue({ code: 'read', message: '读取失败', category: 'io' });
    const hook = renderHook((props) => useFileDigest(props), { initialProps: target, wrapper: Wrapper });
    act(() => hook.result.current.mutate('sha256'));
    await waitFor(() => expect(hook.result.current.errorText).toBe('读取失败'));
    hook.rerender({ ...target, fileId: 'ds:source-a:mft:0:43' });
    expect(hook.result.current.errorText).toBeUndefined();
  });
});
