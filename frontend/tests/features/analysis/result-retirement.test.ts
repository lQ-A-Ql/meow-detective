import { createElement, type PropsWithChildren } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { useAnalysisResultRetirement } from '@/features/analysis/hooks/use-result-retirement';
import { CAPABILITY_MATRIX_QUERY_KEY } from '@/lib/query/cache-invalidation';

describe('analysis result retirement', () => {
  it('invalidates the owning cases capability matrix when a paged result retires', async () => {
    const client = new QueryClient();
    const owning = [...CAPABILITY_MATRIX_QUERY_KEY, 'case-1'];
    const other = [...CAPABILITY_MATRIX_QUERY_KEY, 'case-2'];
    client.setQueryData(owning, { sources: [] });
    client.setQueryData(other, { sources: [] });
    const wrapper = ({ children }: PropsWithChildren) => createElement(QueryClientProvider, { client }, children);
    const error = { code: 'ANALYSIS_RESULT_RETIRED', message: 'result is no longer available' };
    const { rerender, unmount } = renderHook(
      ({ error }: { error: unknown }) => useAnalysisResultRetirement('case-1', error),
      { initialProps: { error: null as unknown }, wrapper },
    );
    expect(client.getQueryState(owning)?.isInvalidated).toBe(false);
    rerender({ error });
    await waitFor(() => expect(client.getQueryState(owning)?.isInvalidated).toBe(true));
    expect(client.getQueryState(other)?.isInvalidated).toBe(false);
    unmount();
    client.clear();
  });
});
