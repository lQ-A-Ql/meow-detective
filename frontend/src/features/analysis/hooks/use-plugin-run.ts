import { useEffect, useRef, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useCurrentCase, useDataSources } from '@/lib/query/case-session';
import { useStructureRunStatus } from '@/features/structure-runs/hooks/use-structure-run-status';
import { runPluginExtraction } from '@/lib/api/analysis';

export function useRunPluginExtraction(dataSourceId?: string) {
  const cache = useQueryClient();
  const currentCase = useCurrentCase();
  const sources = useDataSources();
  const caseId = currentCase.data?.id;
  const [expanded, setExpanded] = useState(false);
  const requestKey = useRef<{ identity: string; key: string }>();
  const completed = useRef<string>();
  const submission = useMutation({
    mutationFn: ({ dataSourceId: sourceId }: { dataSourceId: string }) => {
      const capture = sources.data?.find((source) => source.id === sourceId)?.capture;
      if (!caseId || capture?.source?.caseId !== caseId) {
        throw new Error('A published source capture is required for plugin extraction');
      }
      const identity = JSON.stringify([
        caseId,
        capture.source.sourceId,
        capture.source.revision.toString(),
        capture.acquisitionId,
      ]);
      if (requestKey.current?.identity !== identity) {
        requestKey.current = { identity, key: crypto.randomUUID() };
      }
      return runPluginExtraction({ capture, clientRequestKey: requestKey.current.key });
    },
    onSuccess: () => {
      requestKey.current = undefined;
      void cache.invalidateQueries({ queryKey: ['jobs', 'snapshot', caseId] });
    },
    retry: false,
  });
  const reference =
    submission.data?.caseId === caseId && (!dataSourceId || submission.variables?.dataSourceId === dataSourceId)
      ? submission.data
      : undefined;
  const status = useStructureRunStatus(reference?.runId, expanded);
  const state = status.summary?.state;
  const sourceId = submission.variables?.dataSourceId;
  useEffect(() => {
    if (!reference || !state || state === 'queued' || state === 'running') return;
    const identity = JSON.stringify([caseId, reference.runId, status.summary?.attemptId, state]);
    if (completed.current === identity) return;
    completed.current = identity;
    const keys = [
      ['artifacts'],
      ['timeline'],
      ['analysis', 'case-overview', caseId],
      ['graph', 'snapshot', caseId],
      ['analysis', 'plugin-modules', caseId, sourceId],
      ['analysis', 'plugin-family-entries', caseId, sourceId],
    ];
    for (const queryKey of keys) {
      void cache.invalidateQueries({ queryKey, refetchType: 'active' });
    }
  }, [cache, caseId, reference, sourceId, state, status.summary?.attemptId]);
  return {
    ...submission,
    reference,
    status,
    expanded,
    setExpanded,
    running: submission.isPending || (!!reference && (!state || state === 'queued' || state === 'running')),
  };
}
