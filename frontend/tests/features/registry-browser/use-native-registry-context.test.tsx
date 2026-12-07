import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { useNativeRegistryContext } from '@/features/registry-browser/hooks/use-native-registry-context';
import type { DataSourceSummary } from '@/types/models';

const source: DataSourceSummary = {
  id: 'windows-source',
  name: 'Windows evidence',
  kind: 'raw',
  sourcePath: 'windows.raw',
  importedAt: '2026-12-02T00:00:00Z',
  platform: 'windows',
  importState: 'ready',
  schemaVersion: '2',
  catalogVersion: '18446744073709551615',
  warnings: [],
  linuxRootMounts: [],
  partitions: [
    {
      index: 1,
      name: 'Windows',
      kindLabel: 'NTFS',
      status: 'supported',
      filesystem: 'ntfs',
      offset: 0n,
      length: 4096n,
    },
  ],
};

let client: QueryClient;

beforeEach(() => {
  client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity, gcTime: Infinity } } });
  client.setQueryData(['case', 'current'], { id: 'case-1' });
  client.setQueryData(['case', 'data-sources', 'case-1'], [source]);
});

afterEach(() => {
  cleanup();
  client.clear();
});

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

describe('native registry catalog context', () => {
  it('uses the published catalog version verbatim within the case and source scope', () => {
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });

    expect(result.current).toEqual({
      caseId: 'case-1',
      dataSourceId: source.id,
      sourceRevision: `${source.importedAt}:2:18446744073709551615:1:supported:ntfs`,
    });
    expect(client.isFetching()).toBe(0);
  });

  it('refreshes the revision when the catalog publication changes', async () => {
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });
    const previous = result.current?.sourceRevision;

    act(() => {
      client.setQueryData(['case', 'data-sources', 'case-1'], [{ ...source, catalogVersion: 'catalog-publication-2' }]);
    });

    await waitFor(() => expect(result.current?.sourceRevision).not.toBe(previous));
    expect(result.current?.sourceRevision).toBe(`${source.importedAt}:2:catalog-publication-2:1:supported:ntfs`);
    expect(client.isFetching()).toBe(0);
  });

  it('preserves partition changes in the revision', async () => {
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });

    act(() => {
      client.setQueryData(
        ['case', 'data-sources', 'case-1'],
        [{ ...source, partitions: [{ ...source.partitions![0], status: 'locked', filesystem: 'bitlocker' }] }],
      );
    });

    await waitFor(() => expect(result.current?.sourceRevision).toContain('1:locked:bitlocker'));
    expect(result.current?.caseId).toBe('case-1');
    expect(result.current?.dataSourceId).toBe(source.id);
  });

  it('keeps source and case selection scoped when the catalog version is unchanged', async () => {
    client.setQueryData(['case', 'data-sources', 'case-1'], [source, { ...source, id: 'other-source' }]);
    const { result, rerender } = renderHook(({ id }) => useNativeRegistryContext(id), {
      wrapper,
      initialProps: { id: source.id },
    });
    const revision = result.current?.sourceRevision;
    rerender({ id: 'other-source' });
    expect(result.current).toEqual({ caseId: 'case-1', dataSourceId: 'other-source', sourceRevision: revision });

    act(() => {
      client.setQueryData(['case', 'data-sources', 'case-2'], [{ ...source, id: 'other-source' }]);
      client.setQueryData(['case', 'current'], { id: 'case-2' });
    });

    await waitFor(() => expect(result.current?.caseId).toBe('case-2'));
    expect(result.current?.dataSourceId).toBe('other-source');
    expect(result.current?.sourceRevision).toBe(revision);
  });

  it('supports a source without a published catalog version', () => {
    client.setQueryData(['case', 'data-sources', 'case-1'], [{ ...source, catalogVersion: undefined }]);
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });

    expect(result.current?.sourceRevision).toBe(`${source.importedAt}:2::1:supported:ntfs`);
    expect(client.isFetching()).toBe(0);
  });

  it.each([
    { platform: 'linux' as const, importState: 'ready' },
    { platform: 'windows' as const, importState: 'importing' },
    { platform: 'windows' as const, importState: 'ready_metadata' },
  ])('requires a ready Windows source: $platform / $importState', (overrides) => {
    client.setQueryData(['case', 'data-sources', 'case-1'], [{ ...source, ...overrides }]);
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });

    expect(result.current).toBeUndefined();
  });
});
