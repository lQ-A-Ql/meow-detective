import { createElement, type ReactNode } from 'react';
import { create } from '@bufbuild/protobuf';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { SourceRevisionRefSchema } from '@/gen/proto/meow/common/v1/identity_pb';
import { CarvedArtifactPageSchema } from '@/gen/proto/meow/carving/actions/v1/actions_pb';
import { useCarvingModel } from '@/features/carving/hooks';

function wrapper(client: QueryClient) {
  return function Provider({ children }: { children: ReactNode }) {
    return createElement(QueryClientProvider, { client }, children);
  };
}

describe('useCarvingModel', () => {
  it('uses the supplied source revision and preserves full width range input', () => {
    const client = new QueryClient();
    const source = create(SourceRevisionRefSchema, {
      caseId: 'case',
      sourceId: 'source',
      revision: 18_446_744_073_709_551_615n,
    });
    const { result } = renderHook(() => useCarvingModel('png', source), { wrapper: wrapper(client) });

    act(() => {
      result.current.setOffset('18446744073709551615');
      result.current.setLength('1073741824');
    });

    expect(result.current.supported).toBe(true);
    expect(result.current.valid).toBe(true);
    expect(result.current.offset).toBe('18446744073709551615');
    expect(result.current.length).toBe('1073741824');

    act(() => result.current.setOffset('18446744073709551616'));
    expect(result.current.valid).toBe(false);
  });

  it('keeps cached pages and local state separate when the source revision changes', () => {
    const client = new QueryClient();
    const source = create(SourceRevisionRefSchema, {
      caseId: 'case',
      sourceId: 'source',
      revision: 9_007_199_254_740_993n,
    });
    client.setQueryData(
      ['carving', source.caseId, source.sourceId, source.revision.toString(), '', undefined],
      create(CarvedArtifactPageSchema, { nextCursor: 'original-page' }),
    );
    const { result, rerender } = renderHook(({ revision }) => useCarvingModel('zip', revision), {
      wrapper: wrapper(client),
      initialProps: { revision: source },
    });
    expect(result.current.hasNext).toBe(true);
    act(() => {
      result.current.setOffset('42');
      result.current.setLength('512');
    });

    rerender({ revision: create(SourceRevisionRefSchema, { ...source, revision: source.revision + 1n }) });

    expect(result.current.supported).toBe(true);
    expect(result.current.hasNext).toBe(false);
    expect(result.current.items).toEqual([]);
    expect(result.current.offset).toBe('0');
    expect(result.current.length).toBe('');
  });

  it('keeps an unavailable source idle without starting an evidence task', () => {
    const client = new QueryClient();
    const { result } = renderHook(() => useCarvingModel('png'), { wrapper: wrapper(client) });

    act(() => result.current.start());

    expect(result.current.supported).toBe(false);
    expect(result.current.scanning).toBe(false);
    expect(client.getMutationCache().getAll()).toEqual([]);
  });
});
