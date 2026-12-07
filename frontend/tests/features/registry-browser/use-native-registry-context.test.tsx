import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, renderHook, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { useNativeRegistryContext } from '@/features/registry-browser/hooks/use-native-registry-context';
import type { DataSourceSummary } from '@/types/models';
import { create } from '@bufbuild/protobuf';
import { SourceCaptureRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';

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
  catalogGeneration: 'catalog-generation-1',
  capture: create(SourceCaptureRefSchema, {
    source: { caseId: 'case-1', sourceId: 'windows-source', revision: 18_446_744_073_709_551_615n },
    acquisitionId: 'acquisition',
  }),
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
  it('uses the published source revision and catalog generation independently', () => {
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });

    expect(result.current).toEqual({
      caseId: 'case-1',
      dataSourceId: source.id,
      sourceRevision: source.capture!.source,
      catalogGeneration: 'catalog-generation-1',
    });
    expect(client.isFetching()).toBe(0);
  });

  it('refreshes the catalog generation without inventing a source revision', async () => {
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });
    const previous = result.current?.catalogGeneration;

    act(() => {
      client.setQueryData(
        ['case', 'data-sources', 'case-1'],
        [{ ...source, catalogGeneration: 'catalog-generation-2' }],
      );
    });

    await waitFor(() => expect(result.current?.catalogGeneration).not.toBe(previous));
    expect(result.current?.sourceRevision).toEqual(source.capture!.source);
    expect(result.current?.catalogGeneration).toBe('catalog-generation-2');
    expect(client.isFetching()).toBe(0);
  });

  it('keeps partition metadata independent of the source revision', async () => {
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });

    act(() => {
      client.setQueryData(
        ['case', 'data-sources', 'case-1'],
        [{ ...source, partitions: [{ ...source.partitions![0], status: 'locked', filesystem: 'bitlocker' }] }],
      );
    });

    await waitFor(() => expect(result.current?.sourceRevision).toEqual(source.capture!.source));
    expect(result.current?.caseId).toBe('case-1');
    expect(result.current?.dataSourceId).toBe(source.id);
  });

  it('requires the captured case and source to match the selected source', async () => {
    const other = {
      ...source,
      id: 'other-source',
      capture: create(SourceCaptureRefSchema, {
        source: { caseId: 'case-1', sourceId: 'other-source', revision: 1n },
        acquisitionId: 'other-acquisition',
      }),
    };
    client.setQueryData(['case', 'data-sources', 'case-1'], [source, other]);
    const { result, rerender } = renderHook(({ id }) => useNativeRegistryContext(id), {
      wrapper,
      initialProps: { id: source.id },
    });
    rerender({ id: 'other-source' });
    expect(result.current).toEqual({
      caseId: 'case-1',
      dataSourceId: 'other-source',
      sourceRevision: other.capture.source,
      catalogGeneration: source.catalogGeneration,
    });

    act(() => {
      client.setQueryData(['case', 'data-sources', 'case-2'], [other]);
      client.setQueryData(['case', 'current'], { id: 'case-2' });
    });

    await waitFor(() => expect(result.current).toBeUndefined());
  });

  it('requires a captured source revision and published catalog generation', () => {
    client.setQueryData(['case', 'data-sources', 'case-1'], [{ ...source, catalogGeneration: undefined }]);
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });

    expect(result.current).toBeUndefined();
    expect(client.isFetching()).toBe(0);
  });

  it('rejects a ready source that has no captured revision', () => {
    client.setQueryData(['case', 'data-sources', 'case-1'], [{ ...source, capture: undefined }]);
    const { result } = renderHook(() => useNativeRegistryContext(source.id), { wrapper });
    expect(result.current).toBeUndefined();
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
