import { useInfiniteQuery, useQuery } from '@tanstack/react-query';
import { useMemo } from 'react';
import { getAndroidDeviceInfo, getAndroidPackageSummary } from '@/lib/api/analysis';
import { useCurrentCase } from '@/lib/query/case-session';
import type { AndroidPackageSummary } from '@/types/models';
import { ANALYSIS_QUERY_OPTIONS, ANDROID_PACKAGE_PAGE_SIZE } from '../query-options';
import type { AnalysisSource, OptionalAnalysisPageRequest } from './types';
import { analysisResultQueryKey } from './types';

function mergeAndroidPackagePages(pages: AndroidPackageSummary[]): AndroidPackageSummary | undefined {
  const first = pages[0];
  if (!first) return undefined;
  return {
    ...first,
    packages: pages.flatMap((page) => page.packages),
    warnings: [...new Set(pages.flatMap((page) => page.warnings))],
  };
}

export function useAndroidDeviceInfo(source?: AnalysisSource, enabled = true) {
  const currentCase = useCurrentCase();
  const dataSourceId = source?.id;
  return useQuery({
    queryKey: [
      'analysis',
      'android-device',
      currentCase.data?.id ?? null,
      dataSourceId ?? null,
      analysisResultQueryKey(source?.result),
    ],
    queryFn: () => getAndroidDeviceInfo(currentCase.data!.id, dataSourceId ?? '', source?.result),
    enabled:
      enabled &&
      currentCase.isSuccess &&
      Boolean(currentCase.data) &&
      Boolean(dataSourceId) &&
      source?.platform === 'android',
    retry: false,
    ...ANALYSIS_QUERY_OPTIONS,
  });
}

export function useAndroidPackageSummary(request: OptionalAnalysisPageRequest = {}) {
  const currentCase = useCurrentCase();
  const dataSourceId = request.source?.id;
  const limit = Math.min(request.limit ?? ANDROID_PACKAGE_PAGE_SIZE, ANDROID_PACKAGE_PAGE_SIZE);
  const query = useInfiniteQuery({
    queryKey: [
      'analysis',
      'android-packages',
      currentCase.data?.id ?? null,
      dataSourceId ?? null,
      analysisResultQueryKey(request.source?.result),
      limit,
    ],
    queryFn: ({ pageParam }) =>
      getAndroidPackageSummary({
        caseId: currentCase.data!.id,
        dataSourceId: dataSourceId ?? '',
        result: request.source?.result,
        offset: pageParam,
        limit,
      }),
    initialPageParam: request.offset ?? 0n,
    getNextPageParam: (lastPage, pages) => {
      if (lastPage.packages.length === 0) return undefined;
      const loaded = pages.reduce((total, page) => total + page.packages.length, 0);
      return BigInt(loaded) < lastPage.totalCount ? (request.offset ?? 0n) + BigInt(loaded) : undefined;
    },
    enabled:
      (request.enabled ?? true) &&
      currentCase.isSuccess &&
      Boolean(currentCase.data) &&
      Boolean(dataSourceId) &&
      request.source?.platform === 'android',
    retry: false,
    ...ANALYSIS_QUERY_OPTIONS,
  });
  const data = useMemo(() => mergeAndroidPackagePages(query.data?.pages ?? []), [query.data?.pages]);
  return {
    ...query,
    data,
  };
}
