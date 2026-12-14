import { useEffect } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useEvidenceTask } from '@/features/jobs/hooks/use-evidence-task';
import { getContentIndexCoverage } from '@/lib/api/evidence-tasks';
import { useDataSources } from '@/lib/query/case-session';
import { create } from '@bufbuild/protobuf';
import { ContentIndexRequestSchema } from '@/gen/proto/meow/content/index/v1/index_pb';
export function useContentIndexModel(caseId?: string, sourceId?: string) {
  const sources = useDataSources();
  const sourceRevision = sources.data?.find((source) => source.id === sourceId)?.capture?.source;
  const task = useEvidenceTask(caseId, `content:${sourceId}:${sourceRevision?.revision.toString()}`);
  const cache = useQueryClient();
  const coverage = useQuery({
    queryKey: ['content-coverage', caseId, sourceId, sourceRevision?.revision.toString()],
    enabled: !!caseId && !!sourceId && !!sourceRevision,
    retry: false,
    staleTime: 15_000,
    refetchOnWindowFocus: false,
    queryFn: () => getContentIndexCoverage(caseId!, sourceRevision!),
  });
  useEffect(() => {
    if (task.task?.state === 'completed') {
      void cache.invalidateQueries({ queryKey: ['content-coverage', caseId, sourceId] });
      void cache.resetQueries({ queryKey: ['search', caseId] });
    }
  }, [task.task?.state, task.task?.taskId, cache, caseId, sourceId]);
  return {
    ...task,
    coverage: coverage.data,
    coverageError: coverage.error,
    coverageLoading: coverage.isFetching,
    refresh: () => {
      void coverage.refetch();
    },
    available: !!caseId && !!sourceId && !!sourceRevision,
    build: () => {
      if (caseId && sourceRevision && !task.loading)
        task.start({ kind: 'contentIndex', request: create(ContentIndexRequestSchema, { sourceRevision }) });
    },
  };
}
